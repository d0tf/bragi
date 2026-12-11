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
        let sr = if sample_rate.is_finite() {
            sample_rate.max(8000.0)
        } else {
            48_000.0
        };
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
                let g = if band.gain_db.is_finite() {
                    band.gain_db as f64
                } else {
                    0.0
                };
                let freq_hz = if band.freq_hz.is_finite() {
                    band.freq_hz as f64
                } else {
                    f64::NAN
                };
                let q_factor = if band.q_factor.is_finite() {
                    band.q_factor as f64
                } else {
                    f64::NAN
                };
                let coeffs =
                    BiquadCoeffs::design(band.filter_type, self.sample_rate, freq_hz, q_factor, g);
                if !coeffs.is_identity() && g > max_boost_db {
                    max_boost_db = g;
                }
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
        let preamp_db = if cfg.preamp_db.is_finite() {
            cfg.preamp_db as f64
        } else {
            0.0
        };
        let total_preamp_db = (preamp_db + auto_trim).clamp(-18.0, 12.0);
        self.target_preamp_gain = 10.0_f64.powf(total_preamp_db / 20.0);
        if snap {
            self.current_preamp_gain = self.target_preamp_gain;
        }
    }

    #[inline]
    fn is_bands_settled_identity(&self) -> bool {
        self.bands.iter().all(|b| b.is_settled_identity())
    }

    #[inline]
    pub fn is_flat_settled(&self) -> bool {
        !self.enabled
            || self.bypass
            || (self.is_bands_settled_identity()
                && (self.target_preamp_gain - 1.0).abs() < 1e-6
                && (self.current_preamp_gain - 1.0).abs() < 1e-6
                && !self.limiter_enabled)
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

        let safe_left = if left.is_finite() { left as f64 } else { 0.0 };
        let safe_right = if right.is_finite() { right as f64 } else { 0.0 };

        let preamp_settled_unity = (self.target_preamp_gain - 1.0).abs() < 1e-6
            && (self.current_preamp_gain - 1.0).abs() < 1e-6;
        let (mut l, mut r) = if preamp_settled_unity {
            self.current_preamp_gain = 1.0;
            (safe_left, safe_right)
        } else {
            self.current_preamp_gain +=
                (self.target_preamp_gain - self.current_preamp_gain) * self.smooth_alpha;
            (
                safe_left * self.current_preamp_gain,
                safe_right * self.current_preamp_gain,
            )
        };

        if !self.is_bands_settled_identity() {
            for filter in &mut self.bands {
                (l, r) = filter.process_stereo(l, r);
            }
        }

        if self.limiter_enabled {
            l = soft_knee_limit(l);
            r = soft_knee_limit(r);
        }

        let out_l = if l.is_finite() {
            l.clamp(-1.0, 1.0) as f32
        } else {
            0.0
        };
        let out_r = if r.is_finite() {
            r.clamp(-1.0, 1.0) as f32
        } else {
            0.0
        };
        (out_l, out_r)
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

    #[test]
    fn non_finite_equalizer_config_produces_finite_bit_transparent_output() {
        let mut cfg = EqualizerConfig {
            preamp_db: f32::NAN,
            auto_preamp: true,
            limiter_enabled: false,
            ..Default::default()
        };
        cfg.bands[0].gain_db = f32::NAN;
        cfg.bands[1].gain_db = f32::INFINITY;
        cfg.bands[2].freq_hz = f32::NAN;
        cfg.bands[2].gain_db = 6.0;
        cfg.bands[3].q_factor = f32::NEG_INFINITY;
        cfg.bands[3].gain_db = 6.0;

        let mut eq = EqualizerDsp::new(48_000.0, &cfg);
        assert!(eq.is_flat_settled());
        let (l, r) = eq.process_stereo(0.3125, -0.625);
        assert_eq!(l, 0.3125);
        assert_eq!(r, -0.625);

        // Also test non-snap apply_config with non-finite preamp_db
        cfg.preamp_db = f32::INFINITY;
        eq.apply_config(&cfg, false);
        let (l2, r2) = eq.process_stereo(0.25, -0.75);
        assert!(l2.is_finite() && r2.is_finite());
        assert_eq!(l2, 0.25);
        assert_eq!(r2, -0.75);
    }
}
