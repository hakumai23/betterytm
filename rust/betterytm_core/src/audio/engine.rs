use super::automix::{plan_automix_transition, wsola_time_stretch_stereo, BassCrossover};
use super::decoder::{DecodedStream, MediaInput, StreamingResampler};
use super::dsp::{equal_power_gains, Equalizer10Band, SpectrumAnalyzer};
use super::output::{AudioDeviceInfo, AudioOutputDriver, CpalAudioBackend};
use crate::analysis::BeatAnalysis;
use crossbeam_channel::{unbounded, Receiver, Sender};
use rtrb::RingBuffer;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub artwork_url: Option<String>,
    pub source_uri: Option<String>, // direct local/webdav path or resolved URL
    pub request_headers: HashMap<String, String>,
    pub source_badge: String, // "YTM" | "Local" | "WebDAV" | "Lossless"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackStateSnapshot {
    pub is_playing: bool,
    pub is_buffering: bool,
    pub current_track: Option<QueueTrack>,
    pub current_index: usize,
    pub queue_len: usize,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub anchor_epoch_ms: i64,
    pub volume: f32,
    pub repeat_mode: RepeatMode,
    pub shuffle: bool,
    pub eq_enabled: bool,
    pub eq_bands_db: [f32; 10],
    pub crossfade_seconds: f32,
    pub automix_enabled: bool,
    pub spectrum_bands: [f32; 16],
    pub active_device: Option<String>,
    pub error_message: Option<String>,
}

impl Default for PlaybackStateSnapshot {
    fn default() -> Self {
        Self {
            is_playing: false,
            is_buffering: false,
            current_track: None,
            current_index: 0,
            queue_len: 0,
            position_ms: 0,
            duration_ms: 0,
            anchor_epoch_ms: chrono::Utc::now().timestamp_millis(),
            volume: 1.0,
            repeat_mode: RepeatMode::Off,
            shuffle: false,
            eq_enabled: false,
            eq_bands_db: [0.0; 10],
            crossfade_seconds: 0.0,
            automix_enabled: false,
            spectrum_bands: [0.0; 16],
            active_device: None,
            error_message: None,
        }
    }
}

pub enum EngineCommand {
    LoadAndPlay {
        track: QueueTrack,
        headers: HashMap<String, String>,
        uri: String,
        start_pos_ms: u64,
        beat_analysis: Option<BeatAnalysis>,
    },
    PreloadNext {
        track: QueueTrack,
        headers: HashMap<String, String>,
        uri: String,
        beat_analysis: Option<BeatAnalysis>,
    },
    Play,
    Pause,
    Seek(u64),
    SetVolume(f32),
    SetEq {
        enabled: bool,
        bands_db: [f32; 10],
    },
    SetCrossfade(f32),
    SetAutomix(bool),
    SetPreferredDevice(Option<String>),
    Stop,
}

#[derive(Clone)]
pub struct AudioEngine {
    tx: Sender<EngineCommand>,
    state: Arc<Mutex<PlaybackStateSnapshot>>,
    backend: Arc<dyn AudioOutputDriver>,
    listeners: Arc<Mutex<Vec<Sender<PlaybackStateSnapshot>>>>,
}

impl AudioEngine {
    pub fn with_default_cpal() -> Self {
        Self::new(Arc::new(CpalAudioBackend::new()))
    }

    pub fn new(backend: Arc<dyn AudioOutputDriver>) -> Self {
        let (tx, rx) = unbounded();
        let state = Arc::new(Mutex::new(PlaybackStateSnapshot::default()));
        let listeners = Arc::new(Mutex::new(Vec::new()));

        let state_bg = Arc::clone(&state);
        let backend_bg = Arc::clone(&backend);
        let listeners_bg = Arc::clone(&listeners);

        let _ = std::thread::Builder::new()
            .name("betterytm-dsp-mixer".into())
            .spawn(move || {
                mixer_thread(rx, state_bg, backend_bg, listeners_bg);
            });

        Self {
            tx,
            state,
            backend,
            listeners,
        }
    }

    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn snapshot(&self) -> PlaybackStateSnapshot {
        self.state.lock().expect("state mutex").clone()
    }

    pub fn update_queue_meta(
        &self,
        current_index: usize,
        queue_len: usize,
        repeat_mode: RepeatMode,
        shuffle: bool,
    ) {
        let mut s = self.state.lock().expect("state mutex");
        s.current_index = current_index;
        s.queue_len = queue_len;
        s.repeat_mode = repeat_mode;
        s.shuffle = shuffle;
        drop(s);
        self.notify_listeners();
    }

    pub fn subscribe(&self) -> Receiver<PlaybackStateSnapshot> {
        let (s, r) = unbounded();
        let _ = s.send(self.snapshot());
        self.listeners.lock().expect("listeners mutex").push(s);
        r
    }

    pub fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        self.backend.list_devices()
    }

    fn notify_listeners(&self) {
        let snap = self.snapshot();
        let mut list = self.listeners.lock().expect("listeners mutex");
        list.retain(|tx| tx.send(snap.clone()).is_ok());
    }
}

struct Deck {
    track: QueueTrack,
    decoder: DecodedStream,
    resampler: StreamingResampler,
    frames_emitted: u64,
    analysis: Option<BeatAnalysis>,
}

fn mixer_thread(
    rx: Receiver<EngineCommand>,
    state: Arc<Mutex<PlaybackStateSnapshot>>,
    backend: Arc<dyn AudioOutputDriver>,
    listeners: Arc<Mutex<Vec<Sender<PlaybackStateSnapshot>>>>,
) {
    let mut active: Option<Deck> = None;
    let mut next_deck: Option<Deck> = None;
    let mut eq = Equalizer10Band::new(48_000.0);
    let mut spectrum = SpectrumAnalyzer::new(1024);
    let mut crossover = BassCrossover::new(48_000.0, 180.0);

    let mut producer: Option<rtrb::Producer<f32>> = None;
    let mut output_rate = 48_000u32;
    let mut preferred_device: Option<String> = None;
    let mut crossfade_active = false;
    let mut crossfade_frames_done = 0u64;
    let mut crossfade_total_frames = 0u64;
    let mut stretch_ratio = 1.0f32;
    let mut last_notify = std::time::Instant::now();

    let mut raw_a = Vec::with_capacity(4096);
    let mut resampled_a = Vec::with_capacity(4096);
    let mut raw_b = Vec::with_capacity(4096);
    let mut resampled_b = Vec::with_capacity(4096);
    let mut pending_out: Vec<f32> = Vec::new();
    let mut pending_out_idx: usize = 0;
    let mut pending_b: Vec<f32> = Vec::new();
    let mut crossover_b = BassCrossover::new(48_000.0, 180.0);

    loop {
        loop {
            let cmd = match rx.try_recv() {
                Ok(cmd) => cmd,
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => return,
            };
            match cmd {
                EngineCommand::LoadAndPlay {
                    track,
                    headers,
                    uri,
                    start_pos_ms,
                    beat_analysis,
                } => {
                    {
                        let mut s = state.lock().expect("state");
                        s.is_buffering = true;
                        s.current_track = Some(track.clone());
                        s.error_message = None;
                    }
                    emit(&state, &listeners);

                    if producer.is_none() {
                        let (prod, cons) = RingBuffer::<f32>::new(48_000 * 4);
                        match backend.start(cons, preferred_device.as_deref()) {
                            Ok(()) => {
                                output_rate = backend.sample_rate().max(8000);
                                eq.set_sample_rate(output_rate as f32);
                                crossover = BassCrossover::new(output_rate as f32, 180.0);
                                crossover_b = BassCrossover::new(output_rate as f32, 180.0);
                                producer = Some(prod);
                            }
                            Err(e) => {
                                {
                                    let mut s = state.lock().expect("state");
                                    s.error_message = Some(format!("Audio device error: {e}"));
                                    s.is_buffering = false;
                                    s.is_playing = false;
                                }
                                emit(&state, &listeners);
                                continue;
                            }
                        }
                    }

                    pending_out.clear();
                    pending_out_idx = 0;
                    pending_b.clear();
                    let input = MediaInput::parse(&uri, headers);
                    match DecodedStream::open(&input) {
                        Ok(mut dec) => {
                            if start_pos_ms > 0 {
                                let _ = dec.seek_ms(start_pos_ms);
                            }
                            let dur = dec.duration_ms.unwrap_or(track.duration_ms);
                            let in_rate = dec.sample_rate;
                            let frames_emitted = start_pos_ms * output_rate as u64 / 1000;
                            active = Some(Deck {
                                track: track.clone(),
                                decoder: dec,
                                resampler: StreamingResampler::new(in_rate, output_rate),
                                frames_emitted,
                                analysis: beat_analysis,
                            });
                            next_deck = None;
                            crossfade_active = false;
                            let mut s = state.lock().expect("state");
                            s.is_playing = true;
                            s.is_buffering = false;
                            s.duration_ms = dur;
                            s.position_ms = start_pos_ms;
                            s.anchor_epoch_ms = chrono::Utc::now().timestamp_millis();
                            s.active_device = preferred_device.clone();
                        }
                        Err(e) => {
                            let mut s = state.lock().expect("state");
                            s.is_buffering = false;
                            s.is_playing = false;
                            s.error_message = Some(format!("Decode open error: {e}"));
                        }
                    }
                    emit(&state, &listeners);
                }
                EngineCommand::PreloadNext {
                    track,
                    headers,
                    uri,
                    beat_analysis,
                } => {
                    let input = MediaInput::parse(&uri, headers);
                    if let Ok(dec) = DecodedStream::open(&input) {
                        let in_rate = dec.sample_rate;
                        next_deck = Some(Deck {
                            track,
                            decoder: dec,
                            resampler: StreamingResampler::new(in_rate, output_rate),
                            frames_emitted: 0,
                            analysis: beat_analysis,
                        });
                    }
                }
                EngineCommand::Play => {
                    let mut s = state.lock().expect("state");
                    s.is_playing = active.is_some();
                    s.anchor_epoch_ms = chrono::Utc::now().timestamp_millis();
                    drop(s);
                    emit(&state, &listeners);
                }
                EngineCommand::Pause => {
                    let mut s = state.lock().expect("state");
                    s.is_playing = false;
                    drop(s);
                    emit(&state, &listeners);
                }
                EngineCommand::Seek(ms) => {
                    pending_out.clear();
                    pending_out_idx = 0;
                    if let Some(d) = active.as_mut() {
                        if d.decoder.seek_ms(ms).is_ok() {
                            d.frames_emitted = ms * output_rate as u64 / 1000;
                            let mut s = state.lock().expect("state");
                            s.position_ms = ms;
                            s.anchor_epoch_ms = chrono::Utc::now().timestamp_millis();
                        }
                    }
                    emit(&state, &listeners);
                }
                EngineCommand::SetVolume(v) => {
                    state.lock().expect("state").volume = v.clamp(0.0, 1.0);
                    emit(&state, &listeners);
                }
                EngineCommand::SetEq { enabled, bands_db } => {
                    eq.set_gains(enabled, bands_db);
                    let mut s = state.lock().expect("state");
                    s.eq_enabled = enabled;
                    s.eq_bands_db = bands_db;
                    drop(s);
                    emit(&state, &listeners);
                }
                EngineCommand::SetCrossfade(sec) => {
                    state.lock().expect("state").crossfade_seconds = sec.clamp(0.0, 12.0);
                    emit(&state, &listeners);
                }
                EngineCommand::SetAutomix(on) => {
                    state.lock().expect("state").automix_enabled = on;
                    emit(&state, &listeners);
                }
                EngineCommand::SetPreferredDevice(dev) => {
                    preferred_device = dev.clone();
                    if let Some(prod_prev) = producer.take() {
                        drop(prod_prev);
                        let (prod, cons) = RingBuffer::<f32>::new(48_000 * 4);
                        if backend.start(cons, preferred_device.as_deref()).is_ok() {
                            output_rate = backend.sample_rate().max(8000);
                            eq.set_sample_rate(output_rate as f32);
                            crossover = BassCrossover::new(output_rate as f32, 180.0);
                            crossover_b = BassCrossover::new(output_rate as f32, 180.0);
                            if let Some(d) = active.as_mut() {
                                d.resampler.set_rates(d.decoder.sample_rate, output_rate);
                            }
                            producer = Some(prod);
                        }
                    }
                    state.lock().expect("state").active_device = dev;
                    emit(&state, &listeners);
                }
                EngineCommand::Stop => {
                    active = None;
                    next_deck = None;
                    crossfade_active = false;
                    pending_out.clear();
                    pending_out_idx = 0;
                    pending_b.clear();
                    backend.stop();
                    producer = None;
                    let mut s = state.lock().expect("state");
                    s.is_playing = false;
                    s.position_ms = 0;
                    drop(s);
                    emit(&state, &listeners);
                }
            }
        }

        let (is_playing, volume, crossfade_s, automix) = {
            let s = state.lock().expect("state");
            (
                s.is_playing,
                s.volume,
                s.crossfade_seconds,
                s.automix_enabled,
            )
        };

        if !is_playing || active.is_none() || producer.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(12));
            continue;
        }

        let prod = producer.as_mut().unwrap();
        if pending_out_idx < pending_out.len() {
            let slots = prod.slots();
            let avail = pending_out.len() - pending_out_idx;
            let to_push = slots.min(avail);
            for &sample in &pending_out[pending_out_idx..pending_out_idx + to_push] {
                let _ = prod.push(sample);
            }
            pending_out_idx += to_push;
            if pending_out_idx < pending_out.len() {
                std::thread::sleep(std::time::Duration::from_millis(4));
                continue;
            }
            pending_out.clear();
            pending_out_idx = 0;
        }
        if prod.slots() < 2048 {
            std::thread::sleep(std::time::Duration::from_millis(4));
            continue;
        }

        let deck_a = active.as_mut().unwrap();
        let n_frames = deck_a
            .decoder
            .read_stereo_frames(&mut raw_a, 1024)
            .unwrap_or(0);
        if n_frames == 0 {
            if let Some(mut nb) = next_deck.take() {
                nb.frames_emitted = 0;
                pending_b.clear();
                let dur = nb.decoder.duration_ms.unwrap_or(nb.track.duration_ms);
                let track = nb.track.clone();
                active = Some(nb);
                crossfade_active = false;
                {
                    let mut s = state.lock().expect("state");
                    s.current_track = Some(track);
                    s.duration_ms = dur;
                    s.position_ms = 0;
                    s.anchor_epoch_ms = chrono::Utc::now().timestamp_millis();
                }
                emit(&state, &listeners);
            } else {
                {
                    let mut s = state.lock().expect("state");
                    s.is_playing = false;
                }
                emit(&state, &listeners);
            }
            continue;
        }

        deck_a
            .resampler
            .process(&raw_a[..n_frames * 2], &mut resampled_a);
        let frames_a = resampled_a.len() / 2;
        deck_a.frames_emitted += frames_a as u64;
        let mut emitted_pos_ms = deck_a.frames_emitted * 1000 / output_rate as u64;
        let dur_ms = deck_a
            .decoder
            .duration_ms
            .unwrap_or(deck_a.track.duration_ms);

        // Trigger crossfade or automix when approaching end of Deck A and Deck B is ready
        if !crossfade_active && next_deck.is_some() && dur_ms > 0 {
            let remaining = dur_ms.saturating_sub(emitted_pos_ms);
            let target_cf_ms = if automix {
                if let (Some(oa), Some(ia)) = (
                    deck_a.analysis.as_ref(),
                    next_deck.as_ref().and_then(|d| d.analysis.as_ref()),
                ) {
                    let plan = plan_automix_transition(oa, dur_ms, ia);
                    stretch_ratio = plan.tempo_ratio;
                    plan.transition_duration_ms
                } else {
                    6000
                }
            } else {
                (crossfade_s * 1000.0) as u64
            };
            if target_cf_ms > 200 && remaining <= target_cf_ms {
                crossfade_active = true;
                crossfade_frames_done = 0;
                crossfade_total_frames = (target_cf_ms * output_rate as u64) / 1000;
                pending_b.clear();
            }
        }

        if crossfade_active {
            if let Some(deck_b) = next_deck.as_mut() {
                let target_b_frames = if automix && (stretch_ratio - 1.0).abs() > 0.01 {
                    frames_a.max(4096)
                } else {
                    frames_a
                };
                while (pending_b.len() / 2) < target_b_frames {
                    let nb_frames = deck_b
                        .decoder
                        .read_stereo_frames(&mut raw_b, 1024)
                        .unwrap_or(0);
                    if nb_frames == 0 {
                        break;
                    }
                    deck_b
                        .resampler
                        .process(&raw_b[..nb_frames * 2], &mut resampled_b);
                    pending_b.extend_from_slice(&resampled_b);
                }
                if automix && (stretch_ratio - 1.0).abs() > 0.01 && (pending_b.len() / 2) >= 4096 {
                    pending_b = wsola_time_stretch_stereo(&pending_b, stretch_ratio, output_rate);
                }
                let mix_frames = frames_a.min(pending_b.len() / 2);
                if mix_frames > 0 {
                    for i in 0..mix_frames {
                        let p = (crossfade_frames_done + i as u64) as f32
                            / crossfade_total_frames.max(1) as f32;
                        let (ga, gb) = equal_power_gains(p);
                        if automix {
                            let (low_a, high_a) = crossover
                                .split_low_high(resampled_a[i * 2], resampled_a[i * 2 + 1]);
                            let (low_b, high_b) =
                                crossover_b.split_low_high(pending_b[i * 2], pending_b[i * 2 + 1]);
                            let bass_p = ((p - 0.35) / 0.30).clamp(0.0, 1.0);
                            let (bass_a, bass_b) = equal_power_gains(bass_p);
                            resampled_a[i * 2] =
                                high_a.0 * ga + low_a.0 * bass_a + high_b.0 * gb + low_b.0 * bass_b;
                            resampled_a[i * 2 + 1] =
                                high_a.1 * ga + low_a.1 * bass_a + high_b.1 * gb + low_b.1 * bass_b;
                        } else {
                            resampled_a[i * 2] = resampled_a[i * 2] * ga + pending_b[i * 2] * gb;
                            resampled_a[i * 2 + 1] =
                                resampled_a[i * 2 + 1] * ga + pending_b[i * 2 + 1] * gb;
                        }
                    }
                    pending_b.drain(..mix_frames * 2);
                    crossfade_frames_done += mix_frames as u64;
                    deck_b.frames_emitted += mix_frames as u64;
                    if crossfade_frames_done >= crossfade_total_frames {
                        let nb = next_deck.take().unwrap();
                        let dur = nb.decoder.duration_ms.unwrap_or(nb.track.duration_ms);
                        let track = nb.track.clone();
                        let b_pos_ms = nb.frames_emitted * 1000 / output_rate as u64;
                        emitted_pos_ms = b_pos_ms;
                        pending_b.clear();
                        active = Some(nb);
                        crossfade_active = false;
                        {
                            let mut s = state.lock().expect("state");
                            s.current_track = Some(track);
                            s.duration_ms = dur;
                            s.position_ms = b_pos_ms;
                            s.anchor_epoch_ms = chrono::Utc::now().timestamp_millis();
                        }
                        emit(&state, &listeners);
                    }
                }
            }
        }

        eq.process_interleaved(&mut resampled_a, volume);
        let bands = spectrum.push_stereo(&resampled_a, output_rate);
        let slots = prod.slots();
        let to_push = slots.min(resampled_a.len());
        for &sample in &resampled_a[..to_push] {
            let _ = prod.push(sample);
        }
        if to_push < resampled_a.len() {
            pending_out.extend_from_slice(&resampled_a[to_push..]);
            pending_out_idx = 0;
        }

        {
            let mut s = state.lock().expect("state");
            s.position_ms = emitted_pos_ms;
            s.anchor_epoch_ms = chrono::Utc::now().timestamp_millis();
            s.spectrum_bands = bands;
        }
        if last_notify.elapsed() >= std::time::Duration::from_millis(60) {
            last_notify = std::time::Instant::now();
            emit(&state, &listeners);
        }
    }
}

fn emit(
    state: &Arc<Mutex<PlaybackStateSnapshot>>,
    listeners: &Arc<Mutex<Vec<Sender<PlaybackStateSnapshot>>>>,
) {
    let snap = state.lock().expect("state").clone();
    let mut list = listeners.lock().expect("listeners");
    list.retain(|tx| tx.send(snap.clone()).is_ok());
}
