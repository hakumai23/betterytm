use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::Consumer;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub sample_rate: u32,
}

pub trait AudioOutputDriver: Send + Sync {
    fn sample_rate(&self) -> u32;
    fn list_devices(&self) -> Vec<AudioDeviceInfo>;
    fn start(&self, consumer: Consumer<f32>, preferred_device: Option<&str>) -> Result<()>;
    fn stop(&self);
}

pub struct NullAudioBackend {
    rate: u32,
}

impl NullAudioBackend {
    pub fn new(rate: u32) -> Self {
        Self { rate }
    }
}

impl AudioOutputDriver for NullAudioBackend {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        vec![AudioDeviceInfo {
            name: "Null Headless Audio".into(),
            is_default: true,
            sample_rate: self.rate,
        }]
    }

    fn start(&self, mut consumer: Consumer<f32>, _preferred_device: Option<&str>) -> Result<()> {
        // Drain periodically in tests if needed, or leave to caller
        while consumer.slots() > 0 {
            let _ = consumer.pop();
        }
        Ok(())
    }

    fn stop(&self) {}
}

pub struct CpalAudioBackend {
    stream: Mutex<Option<cpal::Stream>>,
    active_rate: Mutex<u32>,
}

impl Default for CpalAudioBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CpalAudioBackend {
    pub fn new() -> Self {
        Self {
            stream: Mutex::new(None),
            active_rate: Mutex::new(48_000),
        }
    }
}

impl AudioOutputDriver for CpalAudioBackend {
    fn sample_rate(&self) -> u32 {
        *self.active_rate.lock().expect("rate mutex")
    }

    fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        let host = cpal::default_host();
        let def_name = host.default_output_device().map(|d| d.to_string());
        let mut list = Vec::new();
        if let Ok(devices) = host.output_devices() {
            for d in devices {
                let name = d.to_string();
                let is_default = def_name.as_deref() == Some(name.as_str());
                let sr = d
                    .default_output_config()
                    .map(|c| c.sample_rate())
                    .unwrap_or(48_000);
                list.push(AudioDeviceInfo {
                    name,
                    is_default,
                    sample_rate: sr,
                });
            }
        }
        list
    }

    fn start(&self, consumer: Consumer<f32>, preferred_device: Option<&str>) -> Result<()> {
        self.stop();
        let host = cpal::default_host();
        let device = if let Some(pref) = preferred_device {
            host.output_devices()
                .ok()
                .and_then(|mut devs| devs.find(|d| d.to_string() == pref))
                .or_else(|| host.default_output_device())
        } else {
            host.default_output_device()
        }
        .ok_or_else(|| anyhow!("no cpal output device available"))?;

        let default_cfg = device
            .default_output_config()
            .map_err(|e| anyhow!("default output config: {e}"))?;
        let sr = default_cfg.sample_rate();
        let channels = default_cfg.channels().max(1);
        *self.active_rate.lock().expect("rate mutex") = sr;

        let config = cpal::StreamConfig {
            channels,
            sample_rate: sr,
            buffer_size: cpal::BufferSize::Default,
        };

        let ring = Arc::new(Mutex::new(consumer));
        let ring_cb = Arc::clone(&ring);
        let out_ch = channels as usize;

        let stream = device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if let Ok(mut guard) = ring_cb.try_lock() {
                    for frame in data.chunks_exact_mut(out_ch) {
                        let l = guard.pop().unwrap_or(0.0);
                        let r = guard.pop().unwrap_or(0.0);
                        if out_ch == 1 {
                            frame[0] = (l + r) * 0.5;
                        } else {
                            frame[0] = l;
                            frame[1] = r;
                            if out_ch > 2 {
                                frame[2..].fill(0.0);
                            }
                        }
                    }
                } else {
                    data.fill(0.0);
                }
            },
            |err| {
                tracing::warn!("cpal output stream error: {err}");
            },
            None,
        )?;
        stream.play()?;
        *self.stream.lock().expect("stream mutex") = Some(stream);
        Ok(())
    }

    fn stop(&self) {
        let old = self.stream.lock().expect("stream mutex").take();
        drop(old);
    }
}
