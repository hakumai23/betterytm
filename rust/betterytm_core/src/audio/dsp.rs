use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

pub const EQ_FREQS_HZ: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
        }
    }
}

impl Biquad {
    fn set_peaking(&mut self, freq_hz: f32, sample_rate: f32, q: f32, gain_db: f32) {
        if gain_db.abs() < 0.01 || freq_hz >= sample_rate * 0.49 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = std::f32::consts::TAU * freq_hz / sample_rate;
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let out_l = self.b0 * l + self.z1_l;
        self.z1_l = self.b1 * l - self.a1 * out_l + self.z2_l;
        self.z2_l = self.b2 * l - self.a2 * out_l;

        let out_r = self.b0 * r + self.z1_r;
        self.z1_r = self.b1 * r - self.a1 * out_r + self.z2_r;
        self.z2_r = self.b2 * r - self.a2 * out_r;
        (out_l, out_r)
    }
}

pub struct Equalizer10Band {
    bands: [Biquad; 10],
    gains_db: [f32; 10],
    sample_rate: f32,
    enabled: bool,
    preamp_gain: f32,
}

impl Equalizer10Band {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            bands: [Biquad::default(); 10],
            gains_db: [0.0; 10],
            sample_rate: sample_rate.max(8000.0),
            enabled: false,
            preamp_gain: 1.0,
        };
        eq.recompute();
        eq
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if (self.sample_rate - sample_rate).abs() > 1.0 {
            self.sample_rate = sample_rate.max(8000.0);
            self.recompute();
        }
    }

    pub fn set_gains(&mut self, enabled: bool, gains_db: [f32; 10]) {
        self.enabled = enabled;
        self.gains_db = gains_db.map(|g| g.clamp(-12.0, 12.0));
        let max_boost = self.gains_db.iter().copied().fold(0.0f32, f32::max);
        // Gentle headroom preamp when boosting bands
        self.preamp_gain = if enabled && max_boost > 0.5 {
            10.0f32.powf((-max_boost * 0.5) / 20.0)
        } else {
            1.0
        };
        self.recompute();
    }

    fn recompute(&mut self) {
        for (i, b) in self.bands.iter_mut().enumerate() {
            b.set_peaking(EQ_FREQS_HZ[i], self.sample_rate, 1.414, self.gains_db[i]);
        }
    }

    pub fn process_interleaved(&mut self, buf: &mut [f32], master_volume: f32) {
        let vol = master_volume.clamp(0.0, 1.0);
        for frame in buf.as_chunks_mut::<2>().0 {
            let mut l = frame[0];
            let mut r = frame[1];
            if self.enabled {
                l *= self.preamp_gain;
                r *= self.preamp_gain;
                for band in &mut self.bands {
                    (l, r) = band.process_stereo(l, r);
                }
            }
            // Apply volume and smooth tanh soft-limiter against clipping / NaN
            l = soft_limit(l * vol);
            r = soft_limit(r * vol);
            frame[0] = l;
            frame[1] = r;
        }
    }
}

#[inline]
pub fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    if x.abs() <= 0.92 {
        x
    } else {
        x.signum() * (0.92 + 0.08 * ((x.abs() - 0.92) / 0.08).tanh())
    }
}

/// Equal-power crossfade curve: `progress` in `[0.0, 1.0]`.
/// Returns `(outgoing_gain, incoming_gain)` such that `out^2 + in^2 ≈ 1.0`.
#[inline]
pub fn equal_power_gains(progress: f32) -> (f32, f32) {
    let t = progress.clamp(0.0, 1.0);
    let theta = t * std::f32::consts::FRAC_PI_2;
    (theta.cos(), theta.sin())
}

pub struct SpectrumAnalyzer {
    fft_size: usize,
    planner: FftPlanner<f32>,
    window: Vec<f32>,
    ring: Vec<f32>,
    smoothed_bands: [f32; 16],
}

impl SpectrumAnalyzer {
    pub fn new(fft_size: usize) -> Self {
        let n = fft_size.next_power_of_two().max(256);
        let window = (0..n)
            .map(|i| 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos()))
            .collect();
        Self {
            fft_size: n,
            planner: FftPlanner::new(),
            window,
            ring: Vec::with_capacity(n),
            smoothed_bands: [0.0; 16],
        }
    }

    pub fn push_stereo(&mut self, stereo: &[f32], sample_rate: u32) -> [f32; 16] {
        for pair in stereo.as_chunks::<2>().0 {
            self.ring.push((pair[0] + pair[1]) * 0.5);
            if self.ring.len() > self.fft_size {
                let extra = self.ring.len() - self.fft_size;
                self.ring.drain(..extra);
            }
        }
        if self.ring.len() < self.fft_size {
            return self.smoothed_bands;
        }

        let mut buf: Vec<Complex<f32>> = self
            .ring
            .iter()
            .zip(&self.window)
            .map(|(&s, &w)| Complex::new(s * w, 0.0))
            .collect();
        let fft = self.planner.plan_fft_forward(self.fft_size);
        fft.process(&mut buf);

        let bin_hz = sample_rate.max(8000) as f32 / self.fft_size as f32;
        let half = self.fft_size / 2;
        // 16 log-spaced frequency edges from 30 Hz to 16 kHz
        let f_min = 30.0f32;
        let f_max = (sample_rate as f32 * 0.45).clamp(1000.0, 16_000.0);
        for b in 0..16 {
            let f0 = f_min * (f_max / f_min).powf(b as f32 / 16.0);
            let f1 = f_min * (f_max / f_min).powf((b + 1) as f32 / 16.0);
            let k0 = ((f0 / bin_hz).floor() as usize).clamp(1, half - 1);
            let k1 = ((f1 / bin_hz).ceil() as usize).clamp(k0 + 1, half);
            let mut sum = 0.0f32;
            for c in &buf[k0..k1] {
                sum += c.norm() / self.fft_size as f32;
            }
            let avg = sum / (k1 - k0) as f32;
            let db = 20.0 * (avg + 1e-6).log10();
            let norm = ((db + 65.0) / 55.0).clamp(0.0, 1.0);
            self.smoothed_bands[b] = self.smoothed_bands[b] * 0.65 + norm * 0.35;
        }
        self.smoothed_bands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_10_band_keeps_signal_finite_and_bounded() {
        let mut eq = Equalizer10Band::new(48_000.0);
        eq.set_gains(true, [12.0; 10]);
        let mut buf: Vec<f32> = (0..4096)
            .flat_map(|i| {
                let s = (i as f32 * 0.08).sin() * 0.9;
                [s, s]
            })
            .collect();
        eq.process_interleaved(&mut buf, 1.0);
        for &v in &buf {
            assert!(v.is_finite());
            assert!(v.abs() <= 1.001);
        }
    }

    #[test]
    fn equal_power_crossfade_preserves_power() {
        for step in 0..=10 {
            let (a, b) = equal_power_gains(step as f32 / 10.0);
            let power = a * a + b * b;
            assert!((power - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn spectrum_analyzer_highlights_1khz_tone() {
        let mut spec = SpectrumAnalyzer::new(1024);
        let sr = 48_000u32;
        let mut tone = Vec::with_capacity(1024 * 2);
        for i in 0..1024 {
            let s = (std::f32::consts::TAU * 1000.0 * i as f32 / sr as f32).sin() * 0.8;
            tone.push(s);
            tone.push(s);
        }
        let bands = spec.push_stereo(&tone, sr);
        assert!(bands.iter().any(|&v| v > 0.2));
    }
}
