use super::stream_source::HttpMediaSource;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::{
    layouts, AsGenericAudioBufferRef, Audio, AudioBuffer, AudioMut, AudioSpec, Channels,
    GenericAudioBufferRef, Position,
};
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult,
};
use symphonia::core::codecs::registry::RegisterableAudioDecoder;
use symphonia::core::codecs::CodecInfo;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::PacketRef;
use symphonia::core::units::Time;

#[derive(Debug, Clone)]
pub enum MediaInput {
    LocalPath(String),
    HttpUrl {
        url: String,
        headers: HashMap<String, String>,
    },
}

impl MediaInput {
    pub fn parse(source: &str, headers: HashMap<String, String>) -> Self {
        if source.starts_with("http://") || source.starts_with("https://") {
            Self::HttpUrl {
                url: source.to_string(),
                headers,
            }
        } else {
            Self::LocalPath(source.to_string())
        }
    }
}

struct OpusDecoderWrapper {
    inner: Box<dyn AudioDecoder>,
    params: AudioCodecParameters,
    buffer: AudioBuffer<f32>,
    skip: usize,
    gain: f32,
}

impl OpusDecoderWrapper {
    fn open(params: &AudioCodecParameters) -> Result<Box<dyn AudioDecoder>> {
        let mut cloned = params.clone();
        let count = cloned.channels.as_ref().map(|c| c.count()).unwrap_or(2);
        cloned.channels = Some(match count {
            1 => layouts::CHANNEL_LAYOUT_MONO,
            _ => layouts::CHANNEL_LAYOUT_STEREO,
        });

        let mut skip = 0usize;
        let mut gain = 1.0f32;
        if let Some(extra) = cloned.extra_data.as_mut() {
            if extra.len() >= 19 && &extra[..8] == b"OpusHead" {
                skip = u16::from_le_bytes([extra[10], extra[11]]) as usize;
                gain =
                    10f32.powf(i16::from_le_bytes([extra[16], extra[17]]) as f32 / (256.0 * 20.0));
                extra[10] = 0;
                extra[11] = 0;
            }
        }
        let rate = cloned.sample_rate.unwrap_or(48_000);
        skip = skip * rate as usize / 48_000;

        let inner = symphonia_adapter_libopus::OpusDecoder::try_registry_new(
            &cloned,
            &AudioDecoderOptions::default(),
        )
        .map_err(|e| anyhow!("opus open error: {e}"))?;
        let spec = AudioSpec::new(rate, cloned.channels.clone().unwrap());
        Ok(Box::new(Self {
            inner,
            params: cloned,
            buffer: AudioBuffer::new(spec, 5760),
            skip,
            gain,
        }))
    }
}

impl AudioDecoder for OpusDecoderWrapper {
    fn reset(&mut self) {
        self.inner.reset();
        self.skip = 0;
        self.buffer.clear();
    }

    fn codec_info(&self) -> &CodecInfo {
        self.inner.codec_info()
    }

    fn codec_params(&self) -> &AudioCodecParameters {
        &self.params
    }

    fn decode_ref(
        &mut self,
        packet: &PacketRef<'_>,
    ) -> symphonia::core::errors::Result<GenericAudioBufferRef<'_>> {
        let decoded = self.inner.decode_ref(packet)?;
        let mut pcm = Vec::new();
        copy_interleaved_f32(&decoded, &mut pcm);
        let ch = self
            .params
            .channels
            .as_ref()
            .map(|c| c.count())
            .unwrap_or(2)
            .max(1);
        let frames = pcm.len() / ch;
        for v in &mut pcm {
            *v *= self.gain;
        }
        if frames > self.buffer.capacity() {
            let spec = self.buffer.spec().clone();
            self.buffer = AudioBuffer::new(spec, frames.next_power_of_two());
        }
        self.buffer.clear();
        self.buffer.render_uninit(Some(frames));
        self.buffer.copy_from_slice_interleaved(&&pcm[..]);
        self.skip = self.skip.saturating_sub(packet.trim_start.get() as usize);
        let trim = self.skip.min(frames);
        self.skip -= trim;
        self.buffer.trim(trim, 0);
        Ok(self.buffer.as_generic_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        self.inner.finalize()
    }

    fn last_decoded(&self) -> GenericAudioBufferRef<'_> {
        self.buffer.as_generic_audio_buffer_ref()
    }
}

pub struct DecodedStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    pub sample_rate: u32,
    pub duration_ms: Option<u64>,
    layout: Channels,
    pending_stereo: Vec<f32>,
    pending_cursor: usize,
    eof: bool,
}

impl DecodedStream {
    pub fn open(input: &MediaInput) -> Result<Self> {
        let mut hint = Hint::new();
        let mss = match input {
            MediaInput::LocalPath(p) => {
                if let Some(ext) = Path::new(p).extension().and_then(|e| e.to_str()) {
                    hint.with_extension(ext);
                }
                let file = File::open(p)?;
                MediaSourceStream::new(
                    Box::new(file) as Box<dyn MediaSource>,
                    MediaSourceStreamOptions::default(),
                )
            }
            MediaInput::HttpUrl { url, headers } => {
                let http = HttpMediaSource::open(url, headers).map_err(|e| anyhow!(e))?;
                MediaSourceStream::new(
                    Box::new(http) as Box<dyn MediaSource>,
                    MediaSourceStreamOptions::default(),
                )
            }
        };

        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| anyhow!("probe failed: {e}"))?;

        let track = format
            .tracks()
            .iter()
            .find(|t| {
                t.codec_params
                    .as_ref()
                    .and_then(|p| p.audio())
                    .is_some_and(|a| a.sample_rate.is_some())
            })
            .or_else(|| format.tracks().first())
            .ok_or_else(|| anyhow!("no audio track"))?
            .clone();

        let track_id = track.id;
        let codec_params = track
            .codec_params
            .clone()
            .ok_or_else(|| anyhow!("missing codec params"))?;
        let audio = codec_params
            .audio()
            .cloned()
            .ok_or_else(|| anyhow!("not an audio track"))?;

        let sample_rate = audio.sample_rate.unwrap_or(48_000);
        let duration_ms = match (track.time_base, track.duration) {
            (Some(tb), Some(dur)) => {
                let secs = tb.calc_duration_saturating(dur).as_secs_f64();
                (secs > 0.0).then_some((secs * 1000.0).round() as u64)
            }
            _ => track
                .num_frames
                .filter(|&f| f > 0)
                .map(|f| (f * 1000) / sample_rate as u64),
        };

        let decoder = if audio.codec == CODEC_ID_OPUS {
            OpusDecoderWrapper::open(&audio)?
        } else {
            symphonia::default::get_codecs()
                .make_audio_decoder(&audio, &AudioDecoderOptions::default())
                .map_err(|e| anyhow!("make decoder failed: {e}"))?
        };

        let actual_rate = decoder.codec_params().sample_rate.unwrap_or(sample_rate);
        let layout = decoder
            .codec_params()
            .channels
            .clone()
            .unwrap_or(layouts::CHANNEL_LAYOUT_STEREO);

        Ok(Self {
            format,
            decoder,
            track_id,
            sample_rate: actual_rate,
            duration_ms,
            layout,
            pending_stereo: Vec::new(),
            pending_cursor: 0,
            eof: false,
        })
    }

    pub fn seek_ms(&mut self, pos_ms: u64) -> Result<()> {
        let time = Time::try_from_secs_f64(pos_ms as f64 / 1000.0)
            .ok_or_else(|| anyhow!("invalid seek timestamp"))?;
        self.format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| anyhow!("seek failed: {e}"))?;
        self.decoder.reset();
        self.pending_stereo.clear();
        self.pending_cursor = 0;
        self.eof = false;
        Ok(())
    }

    /// Reads up to `max_frames` interleaved stereo f32 frames at `self.sample_rate`.
    /// Returns `Ok(0)` on EOF.
    pub fn read_stereo_frames(&mut self, out: &mut Vec<f32>, max_frames: usize) -> Result<usize> {
        out.clear();
        let wanted_samples = max_frames * 2;

        while out.len() < wanted_samples {
            if self.pending_cursor < self.pending_stereo.len() {
                let avail = self.pending_stereo.len() - self.pending_cursor;
                let take = avail.min(wanted_samples - out.len());
                out.extend_from_slice(
                    &self.pending_stereo[self.pending_cursor..self.pending_cursor + take],
                );
                self.pending_cursor += take;
                if self.pending_cursor >= self.pending_stereo.len() {
                    self.pending_stereo.clear();
                    self.pending_cursor = 0;
                }
                continue;
            }
            if self.eof {
                break;
            }

            let packet = match self.format.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => {
                    self.eof = true;
                    break;
                }
                Err(SymphoniaError::IoError(ref io_err))
                    if io_err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    self.eof = true;
                    break;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(anyhow!("next_packet: {e}")),
            };

            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let mut raw = Vec::new();
                    copy_interleaved_f32(&decoded, &mut raw);
                    let stereo = to_stereo(&raw, &self.layout);
                    self.pending_stereo = stereo;
                    self.pending_cursor = 0;
                }
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(e) => return Err(anyhow!("decode error: {e}")),
            }
        }
        Ok(out.len() / 2)
    }
}

pub fn decode_all_mono(path: &str, max_seconds: u64) -> Result<(Vec<f32>, u32)> {
    let mut dec = DecodedStream::open(&MediaInput::LocalPath(path.to_string()))?;
    let sr = dec.sample_rate;
    let max_frames = (sr as u64 * max_seconds) as usize;
    let mut mono = Vec::new();
    let mut chunk = Vec::new();
    while mono.len() < max_frames {
        let n = dec.read_stereo_frames(&mut chunk, 4096)?;
        if n == 0 {
            break;
        }
        for pair in chunk.as_chunks::<2>().0 {
            mono.push((pair[0] + pair[1]) * 0.5);
        }
    }
    Ok((mono, sr))
}

fn copy_interleaved_f32(buffer: &GenericAudioBufferRef<'_>, dst: &mut Vec<f32>) {
    match buffer {
        GenericAudioBufferRef::F32(buf) => buf.copy_to_vec_interleaved(dst),
        GenericAudioBufferRef::F64(buf) => {
            let mut tmp: Vec<f64> = Vec::new();
            buf.copy_to_vec_interleaved(&mut tmp);
            dst.extend(tmp.iter().map(|v| *v as f32));
        }
        _ => buffer.copy_to_vec_interleaved(dst),
    }
}

fn to_stereo(input: &[f32], layout: &Channels) -> Vec<f32> {
    let ch = layout.count();
    if ch == 2 {
        return input.to_vec();
    }
    if ch == 1 {
        return input.iter().flat_map(|&s| [s, s]).collect();
    }
    if ch == 0 {
        return Vec::new();
    }
    if let Channels::Positioned(pos) = layout {
        let mut l_idx = None;
        let mut r_idx = None;
        for (idx, p) in pos.iter().enumerate() {
            if p == Position::FRONT_LEFT {
                l_idx = Some(idx);
            } else if p == Position::FRONT_RIGHT {
                r_idx = Some(idx);
            }
        }
        if let (Some(li), Some(ri)) = (l_idx, r_idx) {
            return input
                .chunks_exact(ch)
                .flat_map(|f| [f[li], f[ri]])
                .collect();
        }
    }
    input
        .chunks_exact(ch)
        .flat_map(|f| [f[0], f[1.min(ch - 1)]])
        .collect()
}

/// Linear + cubic interpolation streaming resampler for real-time stereo audio.
pub struct StreamingResampler {
    in_rate: u32,
    out_rate: u32,
    pos: f64,
    prev_l: f32,
    prev_r: f32,
}

impl StreamingResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            in_rate: in_rate.max(1),
            out_rate: out_rate.max(1),
            pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
        }
    }

    pub fn set_rates(&mut self, in_rate: u32, out_rate: u32) {
        self.in_rate = in_rate.max(1);
        self.out_rate = out_rate.max(1);
    }

    pub fn process(&mut self, stereo_in: &[f32], stereo_out: &mut Vec<f32>) {
        stereo_out.clear();
        let frames_in = stereo_in.len() / 2;
        if frames_in == 0 {
            return;
        }
        if self.in_rate == self.out_rate {
            stereo_out.extend_from_slice(stereo_in);
            self.prev_l = stereo_in[(frames_in - 1) * 2];
            self.prev_r = stereo_in[(frames_in - 1) * 2 + 1];
            return;
        }
        let step = self.in_rate as f64 / self.out_rate as f64;
        while (self.pos as usize) < frames_in {
            let idx = self.pos.floor() as isize;
            let frac = (self.pos - idx as f64) as f32;

            let (l0, r0) = if idx < 0 {
                (self.prev_l, self.prev_r)
            } else {
                let i = (idx as usize).min(frames_in - 1);
                (stereo_in[i * 2], stereo_in[i * 2 + 1])
            };
            let i1 = if idx < 0 {
                0
            } else {
                ((idx as usize) + 1).min(frames_in - 1)
            };
            let (l1, r1) = (stereo_in[i1 * 2], stereo_in[i1 * 2 + 1]);

            stereo_out.push(l0 + (l1 - l0) * frac);
            stereo_out.push(r0 + (r1 - r0) * frac);
            self.pos += step;
        }
        self.pos -= frames_in as f64;
        if self.pos < -1.0 {
            self.pos = 0.0;
        }
        self.prev_l = stereo_in[(frames_in - 1) * 2];
        self.prev_r = stereo_in[(frames_in - 1) * 2 + 1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_preserves_first_sample_across_chunks() {
        let mut resampler = StreamingResampler::new(44_100, 48_000);
        let chunk_a = vec![0.1f32, -0.1, 0.2, -0.2, 0.3, -0.3];
        let chunk_b = vec![0.4f32, -0.4, 0.5, -0.5, 0.6, -0.6];
        let mut out_a = Vec::new();
        let mut out_b = Vec::new();
        resampler.process(&chunk_a, &mut out_a);
        resampler.process(&chunk_b, &mut out_b);
        assert!((out_a[0] - 0.1).abs() < 1e-4);
        assert!(out_b[0] >= 0.3 && out_b[0] <= 0.5);
    }
}
