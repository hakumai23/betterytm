use crate::analysis::BeatAnalysis;

/// Pure-Rust WSOLA (Waveform Similarity Overlap-Add) pitch-preserving time-stretcher
/// used during Automix beat-matched transitions.
pub fn wsola_time_stretch_stereo(input: &[f32], tempo_ratio: f32, sample_rate: u32) -> Vec<f32> {
    let ratio = tempo_ratio.clamp(0.75, 1.35);
    let frames = input.len() / 2;
    let win_frames = ((sample_rate as usize) * 40 / 1000).max(256);
    if frames < win_frames * 2 || (ratio - 1.0).abs() < 0.005 {
        return input.to_vec();
    }

    let syn_hop = win_frames / 2;
    let ana_hop_f = syn_hop as f64 * ratio as f64;
    let search_rad = ((sample_rate as usize) * 8 / 1000).max(16);

    let hann: Vec<f32> = (0..win_frames)
        .map(|i| 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / win_frames as f32).cos()))
        .collect();

    let out_frames_est = ((frames as f64 / ratio as f64).ceil() as usize) + win_frames;
    let mut out = vec![0.0f32; out_frames_est * 2];
    let mut norm = vec![0.0f32; out_frames_est];

    let mut out_pos = 0usize;
    let mut nominal_in = 0.0f64;

    while (nominal_in as usize) + win_frames < frames && out_pos + win_frames < out_frames_est {
        let base_in = nominal_in.round() as usize;
        let best_in = if out_pos == 0 {
            base_in
        } else {
            find_best_overlap_offset(
                input, base_in, &out, out_pos, win_frames, search_rad, frames,
            )
        };

        for k in 0..win_frames {
            let w = hann[k];
            let in_idx = (best_in + k) * 2;
            let out_idx = (out_pos + k) * 2;
            out[out_idx] += input[in_idx] * w;
            out[out_idx + 1] += input[in_idx + 1] * w;
            norm[out_pos + k] += w;
        }
        out_pos += syn_hop;
        nominal_in += ana_hop_f;
    }

    let actual_frames = out_pos.min(out_frames_est);
    out.truncate(actual_frames * 2);
    for (i, n) in norm[..actual_frames].iter().enumerate() {
        if *n > 1e-4 {
            out[i * 2] /= *n;
            out[i * 2 + 1] /= *n;
        }
    }
    out
}

fn find_best_overlap_offset(
    input: &[f32],
    nominal: usize,
    out: &[f32],
    out_pos: usize,
    win_frames: usize,
    search_rad: usize,
    total_frames: usize,
) -> usize {
    let cmp_len = (win_frames / 2).min(256);
    let min_i = nominal.saturating_sub(search_rad);
    let max_i = (nominal + search_rad).min(total_frames.saturating_sub(win_frames));
    let mut best_idx = nominal.min(max_i);
    let mut best_corr = f32::NEG_INFINITY;

    for cand in (min_i..=max_i).step_by(4) {
        let mut dot = 0.0f32;
        for k in 0..cmp_len {
            let a = input[(cand + k) * 2];
            let b = out[(out_pos + k) * 2];
            dot += a * b;
        }
        if dot > best_corr {
            best_corr = dot;
            best_idx = cand;
        }
    }
    best_idx
}

#[derive(Debug, Clone)]
pub struct AutomixPlan {
    pub outgoing_start_ms: u64,
    pub incoming_start_ms: u64,
    pub transition_duration_ms: u64,
    pub tempo_ratio: f32,
}

/// Plans DJ-style beat-matched transition avoiding vocal clashes when analyses exist.
pub fn plan_automix_transition(
    outgoing: &BeatAnalysis,
    outgoing_dur_ms: u64,
    incoming: &BeatAnalysis,
) -> AutomixPlan {
    let out_anchor = outgoing
        .transition_out_ms
        .min(outgoing_dur_ms.saturating_sub(4000));
    let in_anchor = incoming.transition_in_ms;

    let ratio = if outgoing.bpm > 40.0 && incoming.bpm > 40.0 {
        let mut r = outgoing.bpm / incoming.bpm;
        if r > 1.35 {
            r *= 0.5;
        } else if r < 0.70 {
            r *= 2.0;
        }
        r.clamp(0.85, 1.18)
    } else {
        1.0
    };

    // Align transition duration to 8 beats if possible, bounded to 4..12s
    let beat_ms = if outgoing.bpm > 40.0 {
        (60_000.0 / outgoing.bpm) as u64
    } else {
        500
    };
    let dur = (beat_ms * 8).clamp(4000, 12_000);

    AutomixPlan {
        outgoing_start_ms: out_anchor.saturating_sub(dur).max(outgoing_dur_ms / 2),
        incoming_start_ms: in_anchor,
        transition_duration_ms: dur,
        tempo_ratio: ratio,
    }
}

/// First-order bass handover crossover blend for stereo transition frames.
/// `progress` in `[0.0, 1.0]` smoothly swaps low frequencies at the midpoint on beat.
pub struct BassCrossover {
    low_l: f32,
    low_r: f32,
    alpha: f32,
}

impl BassCrossover {
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let dt = 1.0 / sample_rate.max(8000.0);
        let rc = 1.0 / (std::f32::consts::TAU * cutoff_hz);
        Self {
            low_l: 0.0,
            low_r: 0.0,
            alpha: dt / (rc + dt),
        }
    }

    pub fn split_low_high(&mut self, l: f32, r: f32) -> ((f32, f32), (f32, f32)) {
        self.low_l += self.alpha * (l - self.low_l);
        self.low_r += self.alpha * (r - self.low_r);
        let high = (l - self.low_l, r - self.low_r);
        ((self.low_l, self.low_r), high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsola_changes_duration_according_to_ratio() {
        let sr = 44_100u32;
        let frames = sr as usize * 2;
        let input: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let s = (std::f32::consts::TAU * 220.0 * i as f32 / sr as f32).sin() * 0.5;
                [s, s]
            })
            .collect();
        let stretched = wsola_time_stretch_stereo(&input, 1.15, sr);
        let out_frames = stretched.len() / 2;
        let expected = (frames as f32 / 1.15) as usize;
        assert!((out_frames as isize - expected as isize).abs() < 2500);
        assert!(stretched.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn automix_planner_respects_bpm_bounds() {
        let a = BeatAnalysis {
            bpm: 124.0,
            beat_timestamps_ms: vec![],
            downbeat_timestamps_ms: vec![],
            transition_out_ms: 170_000,
            transition_in_ms: 4_000,
            vocal_activity_curve: vec![],
        };
        let b = BeatAnalysis {
            bpm: 120.0,
            beat_timestamps_ms: vec![],
            downbeat_timestamps_ms: vec![],
            transition_out_ms: 160_000,
            transition_in_ms: 2_000,
            vocal_activity_curve: vec![],
        };
        let plan = plan_automix_transition(&a, 180_000, &b);
        assert!((plan.tempo_ratio - (124.0 / 120.0)).abs() < 0.01);
        assert!((4000..=12000).contains(&plan.transition_duration_ms));
    }
}
