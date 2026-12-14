use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use serde::{Deserialize, Serialize};

pub const BEAT_SAMPLE_RATE: u32 = 22_050;
pub const BEAT_FFT_SIZE: usize = 1024;
pub const BEAT_HOP_SIZE: usize = 441; // 50 fps at 22,050 Hz
pub const BEAT_MELS: usize = 128;
pub const BEAT_WINDOW_FRAMES: usize = 1500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeatAnalysis {
    pub bpm: f32,
    pub beat_timestamps_ms: Vec<u64>,
    pub downbeat_timestamps_ms: Vec<u64>,
    pub transition_out_ms: u64,
    pub transition_in_ms: u64,
    pub vocal_activity_curve: Vec<f32>,
}

/// Core ML BeatThis interface payload: 1500 x 128 Slaney Log-Mel spectrogram
/// serialized as frame-major little-endian f32 bytes (768,000 bytes per 30s window).
pub fn compute_beat_mel_window_bytes(mono_22050: &[f32]) -> Vec<u8> {
    let mel_frames = compute_slaney_mel_spectrogram(mono_22050);
    let mut out = Vec::with_capacity(BEAT_WINDOW_FRAMES * BEAT_MELS * 4);
    for frame_idx in 0..BEAT_WINDOW_FRAMES {
        if let Some(frame) = mel_frames.get(frame_idx) {
            for &val in frame {
                out.extend_from_slice(&val.to_le_bytes());
            }
        } else {
            for _ in 0..BEAT_MELS {
                out.extend_from_slice(&0.0f32.to_le_bytes());
            }
        }
    }
    out
}

pub fn decode_beat_logits_from_coreml(
    beat_bytes: &[u8],
    downbeat_bytes: &[u8],
    duration_ms: u64,
) -> Option<BeatAnalysis> {
    if !beat_bytes.len().is_multiple_of(4)
        || !downbeat_bytes.len().is_multiple_of(4)
        || beat_bytes.is_empty()
    {
        return None;
    }
    let beats_logit: Vec<f32> = beat_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let downbeats_logit: Vec<f32> = downbeat_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();

    let frame_ms = 20u64; // 50 fps
    let mut beat_ts = Vec::new();
    let mut downbeat_ts = Vec::new();
    for (i, &val) in beats_logit.iter().enumerate() {
        let prev = i
            .checked_sub(1)
            .and_then(|j| beats_logit.get(j))
            .copied()
            .unwrap_or(-10.0);
        let next = beats_logit.get(i + 1).copied().unwrap_or(-10.0);
        if val > 0.0 && val >= prev && val >= next {
            let ts = i as u64 * frame_ms;
            if beat_ts
                .last()
                .is_none_or(|&last| ts.saturating_sub(last) >= 200)
            {
                beat_ts.push(ts);
            }
        }
    }
    for (i, &val) in downbeats_logit.iter().enumerate() {
        let prev = i
            .checked_sub(1)
            .and_then(|j| downbeats_logit.get(j))
            .copied()
            .unwrap_or(-10.0);
        let next = downbeats_logit.get(i + 1).copied().unwrap_or(-10.0);
        if val > 0.0 && val >= prev && val >= next {
            let ts = i as u64 * frame_ms;
            if downbeat_ts
                .last()
                .is_none_or(|&last| ts.saturating_sub(last) >= 700)
            {
                downbeat_ts.push(ts);
            }
        }
    }
    let bpm = estimate_bpm_from_beats(&beat_ts).unwrap_or(120.0);
    let transition_in_ms = downbeat_ts.first().copied().unwrap_or(1500);
    let transition_out_ms = downbeat_ts
        .iter()
        .rev()
        .find(|&&t| t + 6000 <= duration_ms)
        .copied()
        .unwrap_or_else(|| duration_ms.saturating_sub(12_000));

    Some(BeatAnalysis {
        bpm,
        beat_timestamps_ms: beat_ts,
        downbeat_timestamps_ms: downbeat_ts,
        transition_out_ms,
        transition_in_ms,
        vocal_activity_curve: Vec::new(),
    })
}

/// Linux / cross-platform pure-Rust DSP analyzer (spectral flux + autocorrelation + vocal band energy).
pub fn analyze_pcm_dsp(mono: &[f32], sample_rate: u32) -> BeatAnalysis {
    let mono_22k = resample_linear_mono(mono, sample_rate, BEAT_SAMPLE_RATE);
    let duration_ms = (mono_22k.len() as u64 * 1000) / BEAT_SAMPLE_RATE as u64;
    if mono_22k.len() < BEAT_FFT_SIZE * 2 {
        return BeatAnalysis {
            bpm: 120.0,
            beat_timestamps_ms: Vec::new(),
            downbeat_timestamps_ms: Vec::new(),
            transition_out_ms: duration_ms.saturating_sub(8000),
            transition_in_ms: 0,
            vocal_activity_curve: Vec::new(),
        };
    }

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(BEAT_FFT_SIZE);
    let hann: Vec<f32> = (0..BEAT_FFT_SIZE)
        .map(|i| {
            0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (BEAT_FFT_SIZE - 1) as f32).cos())
        })
        .collect();

    let n_bins = BEAT_FFT_SIZE / 2 + 1;
    let bin_hz = BEAT_SAMPLE_RATE as f32 / BEAT_FFT_SIZE as f32;
    let v_low = (250.0 / bin_hz).floor() as usize;
    let v_high = ((3400.0 / bin_hz).ceil() as usize).min(n_bins);

    let mut prev_mag = vec![0.0f32; n_bins];
    let mut onset_flux = Vec::new();
    let mut vocal_curve = Vec::new();

    let mut pos = 0usize;
    while pos + BEAT_FFT_SIZE <= mono_22k.len() {
        let mut buf: Vec<Complex<f32>> = mono_22k[pos..pos + BEAT_FFT_SIZE]
            .iter()
            .zip(&hann)
            .map(|(&s, &w)| Complex::new(s * w, 0.0))
            .collect();
        fft.process(&mut buf);

        let mut flux = 0.0f32;
        let mut vocal_e = 0.0f32;
        let mut total_e = 1e-6f32;
        for (k, c) in buf[..n_bins].iter().enumerate() {
            let m = c.norm();
            let diff = m - prev_mag[k];
            if diff > 0.0 {
                flux += diff;
            }
            prev_mag[k] = m;
            let e = m * m;
            total_e += e;
            if k >= v_low && k < v_high {
                vocal_e += e;
            }
        }
        onset_flux.push(flux);
        vocal_curve.push((vocal_e / total_e).clamp(0.0, 1.0));
        pos += BEAT_HOP_SIZE;
    }

    // Autocorrelation on onset flux over 60..190 BPM (fps = 50)
    let fps = 50.0f32;
    let min_lag = (fps * 60.0 / 190.0).floor() as usize;
    let max_lag = (fps * 60.0 / 60.0).ceil() as usize;
    let mut best_lag = 25usize; // 120 BPM
    let mut best_score = f32::NEG_INFINITY;
    let mean_flux = onset_flux.iter().sum::<f32>() / onset_flux.len().max(1) as f32;

    for lag in min_lag..=max_lag.min(onset_flux.len() / 2) {
        let mut ac = 0.0f32;
        for i in 0..onset_flux.len() - lag {
            ac += (onset_flux[i] - mean_flux) * (onset_flux[i + lag] - mean_flux);
        }
        if ac > best_score {
            best_score = ac;
            best_lag = lag;
        }
    }

    let bpm = (60.0 * fps / best_lag as f32).clamp(60.0, 190.0);
    let beat_period_ms = (60_000.0 / bpm).round() as u64;

    // Pick best phase offset matching onset peaks
    let mut best_phase = 0u64;
    let mut best_phase_score = f32::NEG_INFINITY;
    for phase_frames in 0..best_lag {
        let mut s = 0.0f32;
        let mut idx = phase_frames;
        while idx < onset_flux.len() {
            s += onset_flux[idx];
            idx += best_lag;
        }
        if s > best_phase_score {
            best_phase_score = s;
            best_phase = phase_frames as u64 * 20;
        }
    }

    let mut beat_timestamps_ms = Vec::new();
    let mut downbeat_timestamps_ms = Vec::new();
    let mut t = best_phase;
    let mut idx = 0usize;
    while t < duration_ms {
        beat_timestamps_ms.push(t);
        if idx.is_multiple_of(4) {
            downbeat_timestamps_ms.push(t);
        }
        idx += 1;
        t += beat_period_ms.max(200);
    }

    // Downsample vocal activity curve to 1 point per second
    let vocal_1hz: Vec<f32> = vocal_curve
        .chunks(50)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();

    // Pick transition_out near tail where vocal ratio is lowest
    let tail_start_sec = (vocal_1hz.len() * 3 / 4).min(vocal_1hz.len().saturating_sub(4));
    let min_vocal_sec = vocal_1hz[tail_start_sec..]
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(off, _)| tail_start_sec + off)
        .unwrap_or_else(|| (duration_ms / 1000).saturating_sub(8) as usize);

    let transition_out_ms = (min_vocal_sec as u64 * 1000).min(duration_ms.saturating_sub(3000));
    let transition_in_ms = downbeat_timestamps_ms.first().copied().unwrap_or(0);

    BeatAnalysis {
        bpm,
        beat_timestamps_ms,
        downbeat_timestamps_ms,
        transition_out_ms,
        transition_in_ms,
        vocal_activity_curve: vocal_1hz,
    }
}

pub fn resample_linear_mono(input: &[f32], in_rate: u32, out_rate: u32) -> Vec<f32> {
    if in_rate == out_rate || input.is_empty() {
        return input.to_vec();
    }
    let out_len = ((input.len() as u64 * out_rate as u64) / in_rate.max(1) as u64) as usize;
    let step = in_rate as f64 / out_rate.max(1) as f64;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * step;
        let idx = (pos.floor() as usize).min(input.len() - 1);
        let next = (idx + 1).min(input.len() - 1);
        let frac = (pos - idx as f64) as f32;
        out.push(input[idx] + (input[next] - input[idx]) * frac);
    }
    out
}

fn compute_slaney_mel_spectrogram(mono_22k: &[f32]) -> Vec<[f32; BEAT_MELS]> {
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(BEAT_FFT_SIZE);
    let hann: Vec<f32> = (0..BEAT_FFT_SIZE)
        .map(|i| {
            0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (BEAT_FFT_SIZE - 1) as f32).cos())
        })
        .collect();
    let n_bins = BEAT_FFT_SIZE / 2 + 1;
    let fb = build_slaney_filterbank(n_bins, BEAT_SAMPLE_RATE as f32, BEAT_MELS, 30.0, 11_000.0);

    let mut frames = Vec::new();
    let mut pos = 0usize;
    while pos + BEAT_FFT_SIZE <= mono_22k.len() && frames.len() < BEAT_WINDOW_FRAMES {
        let mut buf: Vec<Complex<f32>> = mono_22k[pos..pos + BEAT_FFT_SIZE]
            .iter()
            .zip(&hann)
            .map(|(&s, &w)| Complex::new(s * w, 0.0))
            .collect();
        fft.process(&mut buf);
        let mags: Vec<f32> = buf[..n_bins].iter().map(|c| c.norm()).collect();

        let mut mel_frame = [0.0f32; BEAT_MELS];
        for (m, weights) in fb.iter().enumerate() {
            let mut sum = 0.0f32;
            for (k, &w) in weights.iter().enumerate() {
                sum += mags[k] * w;
            }
            mel_frame[m] = (1.0 + 1000.0 * sum.max(1e-10)).ln();
        }
        frames.push(mel_frame);
        pos += BEAT_HOP_SIZE;
    }
    frames
}

fn hz_to_mel_slaney(hz: f32) -> f32 {
    let f_min = 0.0f32;
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0f32;
    let min_log_mel = (min_log_hz - f_min) / f_sp;
    let logstep = (6.4f32).ln() / 27.0;
    if hz >= min_log_hz {
        min_log_mel + (hz / min_log_hz).ln() / logstep
    } else {
        (hz - f_min) / f_sp
    }
}

fn mel_to_hz_slaney(mel: f32) -> f32 {
    let f_min = 0.0f32;
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0f32;
    let min_log_mel = (min_log_hz - f_min) / f_sp;
    let logstep = (6.4f32).ln() / 27.0;
    if mel >= min_log_mel {
        min_log_hz * (logstep * (mel - min_log_mel)).exp()
    } else {
        f_min + f_sp * mel
    }
}

fn build_slaney_filterbank(
    n_bins: usize,
    sample_rate: f32,
    n_mels: usize,
    f_min: f32,
    f_max: f32,
) -> Vec<Vec<f32>> {
    let m_min = hz_to_mel_slaney(f_min);
    let m_max = hz_to_mel_slaney(f_max);
    let pts: Vec<f32> = (0..=n_mels + 1)
        .map(|i| mel_to_hz_slaney(m_min + (m_max - m_min) * i as f32 / (n_mels + 1) as f32))
        .collect();
    let freqs: Vec<f32> = (0..n_bins)
        .map(|k| k as f32 * (sample_rate * 0.5) / (n_bins - 1) as f32)
        .collect();

    let mut bank = Vec::with_capacity(n_mels);
    for m in 0..n_mels {
        let f_l = pts[m];
        let f_c = pts[m + 1];
        let f_r = pts[m + 2];
        let enorm = 2.0 / (f_r - f_l).max(1e-6);
        let mut row = vec![0.0f32; n_bins];
        for (k, &f) in freqs.iter().enumerate() {
            let lower = (f - f_l) / (f_c - f_l).max(1e-6);
            let upper = (f_r - f) / (f_r - f_c).max(1e-6);
            row[k] = lower.min(upper).max(0.0) * enorm;
        }
        bank.push(row);
    }
    bank
}

fn estimate_bpm_from_beats(beats: &[u64]) -> Option<f32> {
    if beats.len() < 2 {
        return None;
    }
    let mut diffs: Vec<u64> = beats
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0]))
        .filter(|&d| d > 200 && d < 1500)
        .collect();
    if diffs.is_empty() {
        return None;
    }
    diffs.sort_unstable();
    let median = diffs[diffs.len() / 2] as f32;
    Some((60_000.0 / median).clamp(50.0, 220.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsp_analyzer_estimates_120_bpm_click_track() {
        let sr = 22_050u32;
        let mut mono = vec![0.0f32; sr as usize * 12];
        // Click every 0.5s (120 BPM)
        for sec_half in 0..24 {
            let start = sec_half * (sr as usize / 2);
            for k in 0..300 {
                if start + k < mono.len() {
                    mono[start + k] = (k as f32 * 0.4).sin() * 0.9;
                }
            }
        }
        let analysis = analyze_pcm_dsp(&mono, sr);
        assert!(
            (analysis.bpm - 120.0).abs() < 6.0,
            "got bpm {}",
            analysis.bpm
        );
        assert!(!analysis.beat_timestamps_ms.is_empty());
    }

    #[test]
    fn coreml_mel_window_matches_exact_contract_bytes() {
        let audio = vec![0.1f32; 22_050 * 31];
        let bytes = compute_beat_mel_window_bytes(&audio);
        assert_eq!(bytes.len(), BEAT_WINDOW_FRAMES * BEAT_MELS * 4);
    }
}
