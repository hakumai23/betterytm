use rustfft::num_complex::Complex;
use rustfft::FftPlanner;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SegmentMapEntry {
    pub primary_start_ms: u64,
    pub counterpart_start_ms: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VersionTimeMap {
    pub segments: Vec<SegmentMapEntry>,
}

impl VersionTimeMap {
    pub fn from_segments(mut segments: Vec<SegmentMapEntry>) -> Self {
        segments.sort_by_key(|s| s.primary_start_ms);
        Self { segments }
    }

    pub fn map(&self, pos_ms: u64) -> u64 {
        if self.segments.is_empty() {
            return pos_ms;
        }
        for seg in &self.segments {
            let end = seg.primary_start_ms.saturating_add(seg.duration_ms);
            if pos_ms >= seg.primary_start_ms && pos_ms <= end {
                let offset = pos_ms - seg.primary_start_ms;
                return seg.counterpart_start_ms.saturating_add(offset);
            }
        }
        if let Some(first) = self.segments.first() {
            if pos_ms < first.primary_start_ms {
                let delta = first.primary_start_ms - pos_ms;
                return first.counterpart_start_ms.saturating_sub(delta);
            }
        }
        if let Some(last) = self.segments.last() {
            let last_end = last.primary_start_ms.saturating_add(last.duration_ms);
            let extra = pos_ms.saturating_sub(last_end);
            return last
                .counterpart_start_ms
                .saturating_add(last.duration_ms)
                .saturating_add(extra);
        }
        pos_ms
    }

    pub fn inverted(&self) -> Self {
        let mut swapped: Vec<SegmentMapEntry> = self
            .segments
            .iter()
            .map(|s| SegmentMapEntry {
                primary_start_ms: s.counterpart_start_ms,
                counterpart_start_ms: s.primary_start_ms,
                duration_ms: s.duration_ms,
            })
            .collect();
        swapped.sort_by_key(|s| s.primary_start_ms);
        Self { segments: swapped }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioAlignmentResult {
    /// Positive means target starts later (target_pos = source_pos + offset_ms)
    pub offset_ms: i64,
    pub confidence: f32,
}

/// Computes normalized RMS energy envelope cross-correlation matching BitChord's VersionAudioAligner:
/// 40ms window, 10ms hop, FFT centered cross-correlation up to ±40s lag, min confidence 0.40.
pub fn estimate_envelope_offset(
    source_mono: &[f32],
    target_mono: &[f32],
    sample_rate: u32,
) -> Option<AudioAlignmentResult> {
    if sample_rate == 0 || source_mono.is_empty() || target_mono.is_empty() {
        return None;
    }
    let max_samples = (45 * sample_rate) as usize;
    let env_a = rms_envelope(
        &source_mono[..source_mono.len().min(max_samples)],
        sample_rate,
    );
    let env_b = rms_envelope(
        &target_mono[..target_mono.len().min(max_samples)],
        sample_rate,
    );
    if env_a.len() < 32 || env_b.len() < 32 {
        return None;
    }

    let n = (env_a.len() + env_b.len()).next_power_of_two();
    let mean_a = env_a.iter().sum::<f32>() / env_a.len() as f32;
    let mean_b = env_b.iter().sum::<f32>() / env_b.len() as f32;

    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    let mut buf_a = vec![Complex::new(0.0f32, 0.0f32); n];
    let mut buf_b = vec![Complex::new(0.0f32, 0.0f32); n];
    for (i, &v) in env_a.iter().enumerate() {
        let d = v - mean_a;
        norm_a += (d as f64) * (d as f64);
        buf_a[i].re = d;
    }
    for (i, &v) in env_b.iter().enumerate() {
        let d = v - mean_b;
        norm_b += (d as f64) * (d as f64);
        buf_b[i].re = d;
    }
    let denom = (norm_a * norm_b).sqrt();
    if denom < 1e-9 {
        return None;
    }

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let ifft = planner.plan_fft_inverse(n);
    fft.process(&mut buf_a);
    fft.process(&mut buf_b);

    // XCORR[k] = sum_i env_b[i + k] * env_a[i] -> conj(A) * B
    let mut prod = vec![Complex::new(0.0f32, 0.0f32); n];
    for i in 0..n {
        prod[i] = buf_a[i].conj() * buf_b[i];
    }
    ifft.process(&mut prod);

    let max_lag_frames = (40_000 / 10).min(env_a.len().max(env_b.len()) as i32);
    let mut best_lag: i32 = 0;
    let mut best_corr: f64 = -1.0;

    for lag in -max_lag_frames..=max_lag_frames {
        let idx = if lag >= 0 {
            lag as usize
        } else {
            n - (-lag) as usize
        };
        let corr = (prod[idx].re as f64) / (n as f64 * denom);
        if corr > best_corr {
            best_corr = corr;
            best_lag = lag;
        }
    }

    if best_corr < 0.40 || best_lag.abs() >= max_lag_frames {
        return None;
    }
    Some(AudioAlignmentResult {
        offset_ms: best_lag as i64 * 10,
        confidence: best_corr as f32,
    })
}

fn rms_envelope(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    let win = ((sample_rate as usize) * 40 / 1000).max(1);
    let hop = ((sample_rate as usize) * 10 / 1000).max(1);
    let mut out = Vec::with_capacity(samples.len() / hop + 1);
    let mut i = 0;
    while i + win <= samples.len() {
        let sum_sq: f32 = samples[i..i + win].iter().map(|&x| x * x).sum();
        out.push((sum_sq / win as f32).sqrt());
        i += hop;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_time_map_maps_and_inverts() {
        let map = VersionTimeMap::from_segments(vec![
            SegmentMapEntry {
                primary_start_ms: 0,
                counterpart_start_ms: 5_000,
                duration_ms: 30_000,
            },
            SegmentMapEntry {
                primary_start_ms: 30_000,
                counterpart_start_ms: 40_000,
                duration_ms: 20_000,
            },
        ]);
        assert_eq!(map.map(10_000), 15_000);
        assert_eq!(map.map(35_000), 45_000);
        let inv = map.inverted();
        assert_eq!(inv.map(15_000), 10_000);
        assert_eq!(inv.map(45_000), 35_000);
    }

    #[test]
    fn envelope_offset_detects_intro_delay() {
        let sr = 8000u32;
        let mut base = vec![0.0f32; sr as usize * 8];
        for (i, s) in base.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let amp = if ((t * 2.0) as i32) % 2 == 0 {
                0.8
            } else {
                0.1
            };
            *s = amp * (t * 440.0 * std::f32::consts::TAU).sin();
        }
        // Delay target by 1.5 seconds (1500ms)
        let mut delayed = vec![0.0f32; (sr as f32 * 1.5) as usize];
        delayed.extend_from_slice(&base);

        let res = estimate_envelope_offset(&base, &delayed, sr).expect("aligned");
        assert!((res.offset_ms - 1500).abs() <= 40, "got {}", res.offset_ms);
        assert!(res.confidence >= 0.40);
    }
}
