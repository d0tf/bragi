use crate::audio::dsp::biquad::{BiquadCoeffs, SmoothStereoBiquad};
use crate::config::EqualizerConfig;

/// Audiophile 10-band series-cascaded stereo Equalizer + Preamp + Auto-Headroom + Soft-Knee Limiter.
pub struct EqualizerDsp {
    sample_rate: f64,
    bands: Vec<SmoothStereoBiquad>,
    enabled: bool,
    bypass: bool,
    limiter_enabled: bool,
    current_preamp_gain: f64,
    target_preamp_gain: f64,
    smooth_alpha: f64,
}

impl EqualizerDsp {
    pub fn new(sample_rate: f64, cfg: &EqualizerConfig) -> Self {
        let sr = sample_rate.max(8000.0);
        let smooth_alpha = 1.0 - (-1.0 / (0.015 * sr)).exp();
        let mut dsp = Self {
            sample_rate: sr,
            bands: (0..10).map(|_| SmoothStereoBiquad::new(sr)).collect(),
            enabled: cfg.enabled,
            bypass: cfg.bypass,
            limiter_enabled: cfg.limiter_enabled,
            current_preamp_gain: 1.0,
            target_preamp_gain: 1.0,
            smooth_alpha,
        };
        dsp.apply_config(cfg, true);
        dsp
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64, cfg: &EqualizerConfig) {
        if (self.sample_rate - sample_rate).abs() < 1.0 {
            return;
        }
        *self = Self::new(sample_rate, cfg);
    }

    pub fn apply_config(&mut self, cfg: &EqualizerConfig, snap: bool) {
        self.enabled = cfg.enabled;
        self.bypass = cfg.bypass;
        self.limiter_enabled = cfg.limiter_enabled;

        let mut max_boost_db = 0.0_f64;
        for (i, filter) in self.bands.iter_mut().enumerate() {
            if let Some(band) = cfg.bands.get(i) {
                let g = band.gain_db as f64;
                if g > max_boost_db {
                    max_boost_db = g;
                }
                let coeffs = BiquadCoeffs::design(
                    band.filter_type,
                    self.sample_rate,
                    band.freq_hz as f64,
                    band.q_factor as f64,
                    g,
                );
                filter.set_target(coeffs);
            } else {
                filter.set_target(BiquadCoeffs::identity());
            }
            if snap {
                filter.snap_to_target();
            }
        }

        // Auto-preamp headroom gently pulls down preamp if total boost exceeds 0dB and user enabled auto_preamp
        let auto_trim = if cfg.auto_preamp && max_boost_db > 1.0 {
            -(max_boost_db * 0.45).min(6.0)
        } else {
            0.0
        };
        let total_preamp_db = (cfg.preamp_db as f64 + auto_trim).clamp(-18.0, 12.0);
        self.target_preamp_gain = 10.0_f64.powf(total_preamp_db / 20.0);
        if snap {
            self.current_preamp_gain = self.target_preamp_gain;
        }
    }

    pub fn reset_state(&mut self) {
        for b in &mut self.bands {
            b.reset();
        }
    }

    /// Process a single stereo sample pair through Preamp -> 10-band Series Cascade -> Soft Limiter.
    #[inline]
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        if !self.enabled || self.bypass {
            return (left, right);
        }

        self.current_preamp_gain +=
            (self.target_preamp_gain - self.current_preamp_gain) * self.smooth_alpha;

        let mut l = (left as f64) * self.current_preamp_gain;
        let mut r = (right as f64) * self.current_preamp_gain;

        for filter in &mut self.bands {
            (l, r) = filter.process_stereo(l, r);
        }

        if self.limiter_enabled {
            l = soft_knee_limit(l);
            r = soft_knee_limit(r);
        }

        (l.clamp(-1.0, 1.0) as f32, r.clamp(-1.0, 1.0) as f32)
    }
}

/// Smooth soft-knee saturator above -0.9 dBFS (~0.90 linear) that prevents harsh digital clipping
/// while remaining completely linear below threshold.
#[inline]
fn soft_knee_limit(x: f64) -> f64 {
    const THRESHOLD: f64 = 0.90;
    const CEILING: f64 = 0.995;
    let abs_x = x.abs();
    if abs_x <= THRESHOLD {
        x
    } else {
        let excess = abs_x - THRESHOLD;
        let headroom = CEILING - THRESHOLD;
        let compressed = THRESHOLD + headroom * (excess / headroom).tanh();
        x.signum() * compressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::build_bands_from_gains;
    use std::f64::consts::PI;

    #[test]
    fn flat_eq_preserves_signal_unity_gain() {
        let cfg = EqualizerConfig::default();
        let mut eq = EqualizerDsp::new(48_000.0, &cfg);
        let (l, r) = eq.process_stereo(0.35, -0.5);
        assert!((l - 0.35).abs() < 1e-6);
        assert!((r + 0.5).abs() < 1e-6);
    }

    #[test]
    fn bass_boost_increases_64hz_rms_without_affecting_8khz() {
        let cfg = EqualizerConfig {
            auto_preamp: false,
            limiter_enabled: false,
            bands: build_bands_from_gains([0.0, 9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ..Default::default()
        };

        let sr = 48_000.0;
        let mut eq_low = EqualizerDsp::new(sr, &cfg);
        let mut eq_high = EqualizerDsp::new(sr, &cfg);

        let mut low_in_sq = 0.0;
        let mut low_out_sq = 0.0;
        let mut hi_in_sq = 0.0;
        let mut hi_out_sq = 0.0;

        for n in 0..8000 {
            let t = n as f64 / sr;
            let s_low = (2.0 * PI * 64.0 * t).sin() as f32 * 0.1;
            let (ol, _) = eq_low.process_stereo(s_low, s_low);
            let s_hi = (2.0 * PI * 8000.0 * t).sin() as f32 * 0.1;
            let (oh, _) = eq_high.process_stereo(s_hi, s_hi);
            if n > 2000 {
                low_in_sq += (s_low as f64).powi(2);
                low_out_sq += (ol as f64).powi(2);
                hi_in_sq += (s_hi as f64).powi(2);
                hi_out_sq += (oh as f64).powi(2);
            }
        }

        let low_gain_db = 10.0 * (low_out_sq / low_in_sq).log10();
        let hi_gain_db = 10.0 * (hi_out_sq / hi_in_sq).log10();
        assert!(
            (low_gain_db - 9.0).abs() < 0.6,
            "expected ~9dB, got {low_gain_db}"
        );
        assert!(
            hi_gain_db.abs() < 0.3,
            "expected ~0dB at 8kHz, got {hi_gain_db}"
        );
    }

    #[test]
    fn limiter_prevents_hard_clipping_under_heavy_overdrive() {
        let cfg = EqualizerConfig {
            auto_preamp: false,
            preamp_db: 12.0,
            limiter_enabled: true,
            ..Default::default()
        };
        let mut eq = EqualizerDsp::new(48_000.0, &cfg);
        let (l, r) = eq.process_stereo(0.85, -0.95);
        assert!(l.abs() < 0.996);
        assert!(r.abs() < 0.996);
    }

    #[test]
    fn bypass_returns_bit_identical_samples() {
        let cfg = EqualizerConfig {
            bypass: true,
            preamp_db: 12.0,
            ..Default::default()
        };
        let mut eq = EqualizerDsp::new(48_000.0, &cfg);
        let (l, r) = eq.process_stereo(0.123456, -0.654321);
        assert_eq!(l, 0.123456);
        assert_eq!(r, -0.654321);
    }
}
