use crate::config::FilterType;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self::identity()
    }
}

impl BiquadCoeffs {
    pub const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    #[inline]
    pub fn is_identity(&self) -> bool {
        (self.b0 - 1.0).abs() < 1e-9
            && self.b1.abs() < 1e-9
            && self.b2.abs() < 1e-9
            && self.a1.abs() < 1e-9
            && self.a2.abs() < 1e-9
    }

    /// Robert Bristow-Johnson Audio EQ Cookbook formulas in f64 precision.
    pub fn design(
        filter_type: FilterType,
        sample_rate: f64,
        freq_hz: f64,
        q: f64,
        gain_db: f64,
    ) -> Self {
        if !sample_rate.is_finite()
            || !freq_hz.is_finite()
            || !q.is_finite()
            || !gain_db.is_finite()
            || gain_db.abs() < 1e-4
            || sample_rate <= 0.0
        {
            return Self::identity();
        }

        let sr = sample_rate.max(8000.0);
        let fc = freq_hz.clamp(20.0, sr * 0.47);
        let q = q.clamp(0.25, 12.0);
        let gain_db = gain_db.clamp(-18.0, 18.0);

        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match filter_type {
            FilterType::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            FilterType::Lowshelf => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            FilterType::Highshelf => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
        };

        let out = Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        };
        if out.b0.is_finite()
            && out.b1.is_finite()
            && out.b2.is_finite()
            && out.a1.is_finite()
            && out.a2.is_finite()
        {
            out
        } else {
            Self::identity()
        }
    }

    /// Exact magnitude response |H(e^{jω})| in dB at `freq_hz`.
    pub fn magnitude_db(&self, sample_rate: f64, freq_hz: f64) -> f64 {
        let w = 2.0 * PI * freq_hz / sample_rate;
        let cos1 = w.cos();
        let sin1 = w.sin();
        let cos2 = (2.0 * w).cos();
        let sin2 = (2.0 * w).sin();

        let num_re = self.b0 + self.b1 * cos1 + self.b2 * cos2;
        let num_im = -(self.b1 * sin1 + self.b2 * sin2);
        let den_re = 1.0 + self.a1 * cos1 + self.a2 * cos2;
        let den_im = -(self.a1 * sin1 + self.a2 * sin2);

        let mag_sq =
            (num_re * num_re + num_im * num_im) / (den_re * den_re + den_im * den_im).max(1e-24);
        10.0 * mag_sq.max(1e-24).log10()
    }
}

/// Direct Form II Transposed stereo biquad filter with per-sample coefficient smoothing
/// so live slider drags never click, pop, or zipper.
#[derive(Debug, Clone)]
pub struct SmoothStereoBiquad {
    current: BiquadCoeffs,
    target: BiquadCoeffs,
    smooth_alpha: f64,
    settled_identity: bool,
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl SmoothStereoBiquad {
    pub fn new(sample_rate: f64) -> Self {
        // ~15ms exponential smoothing time constant
        let sr = if sample_rate.is_finite() {
            sample_rate.max(8000.0)
        } else {
            48_000.0
        };
        let smooth_alpha = 1.0 - (-1.0 / (0.015 * sr)).exp();
        Self {
            current: BiquadCoeffs::identity(),
            target: BiquadCoeffs::identity(),
            smooth_alpha,
            settled_identity: true,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
        }
    }

    pub fn set_target(&mut self, coeffs: BiquadCoeffs) {
        self.target = coeffs;
        if !coeffs.is_identity() {
            self.settled_identity = false;
        }
    }

    pub fn snap_to_target(&mut self) {
        self.current = self.target;
        self.settled_identity = self.target.is_identity();
        if self.settled_identity {
            self.current = BiquadCoeffs::identity();
            self.reset();
        }
    }

    pub fn is_settled_identity(&self) -> bool {
        self.settled_identity
    }

    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline]
    pub fn process_stereo(&mut self, left: f64, right: f64) -> (f64, f64) {
        if self.settled_identity {
            return (left, right);
        }

        let a = self.smooth_alpha;
        self.current.b0 += (self.target.b0 - self.current.b0) * a;
        self.current.b1 += (self.target.b1 - self.current.b1) * a;
        self.current.b2 += (self.target.b2 - self.current.b2) * a;
        self.current.a1 += (self.target.a1 - self.current.a1) * a;
        self.current.a2 += (self.target.a2 - self.current.a2) * a;

        if self.target.is_identity() && self.current.is_identity() {
            self.current = BiquadCoeffs::identity();
            self.reset();
            self.settled_identity = true;
            return (left, right);
        }

        let c = self.current;

        let out_l = c.b0 * left + self.z1_l;
        self.z1_l = c.b1 * left - c.a1 * out_l + self.z2_l;
        self.z2_l = c.b2 * left - c.a2 * out_l;

        let out_r = c.b0 * right + self.z1_r;
        self.z1_r = c.b1 * right - c.a1 * out_r + self.z2_r;
        self.z2_r = c.b2 * right - c.a2 * out_r;

        (out_l, out_r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_filter_is_bit_transparent() {
        let mut f = SmoothStereoBiquad::new(48_000.0);
        f.set_target(BiquadCoeffs::design(
            FilterType::Peaking,
            48_000.0,
            1000.0,
            1.414,
            0.0,
        ));
        f.snap_to_target();
        let (l, r) = f.process_stereo(0.42, -0.73);
        assert!((l - 0.42).abs() < 1e-12);
        assert!((r + 0.73).abs() < 1e-12);
    }

    #[test]
    fn peaking_boost_matches_target_db_at_center_freq() {
        let c = BiquadCoeffs::design(FilterType::Peaking, 48_000.0, 1000.0, 1.414, 6.0);
        let mag_center = c.magnitude_db(48_000.0, 1000.0);
        let mag_far = c.magnitude_db(48_000.0, 16000.0);
        assert!((mag_center - 6.0).abs() < 0.05);
        assert!(mag_far.abs() < 0.25);
    }

    #[test]
    fn non_finite_design_inputs_return_identity_and_bit_transparent_output() {
        for (sr, freq, q, gain) in [
            (f64::NAN, 1000.0, 1.0, 6.0),
            (f64::INFINITY, 1000.0, 1.0, 6.0),
            (48_000.0, f64::NAN, 1.0, 6.0),
            (48_000.0, f64::INFINITY, 1.0, 6.0),
            (48_000.0, 1000.0, f64::NAN, 6.0),
            (48_000.0, 1000.0, f64::NEG_INFINITY, 6.0),
            (48_000.0, 1000.0, 1.0, f64::NAN),
            (48_000.0, 1000.0, 1.0, f64::INFINITY),
        ] {
            let c = BiquadCoeffs::design(FilterType::Peaking, sr, freq, q, gain);
            assert!(
                c.is_identity(),
                "expected identity for ({sr}, {freq}, {q}, {gain})"
            );
            let mut f = SmoothStereoBiquad::new(48_000.0);
            f.set_target(c);
            f.snap_to_target();
            assert!(f.is_settled_identity());
            let (l, r) = f.process_stereo(0.42, -0.73);
            assert_eq!(l, 0.42);
            assert_eq!(r, -0.73);
        }
    }

    #[test]
    fn smooth_biquad_identity_fast_path_and_transitions() {
        let mut f = SmoothStereoBiquad::new(48_000.0);
        assert!(f.is_settled_identity());
        let (l, r) = f.process_stereo(0.123456, -0.654321);
        assert_eq!(l, 0.123456);
        assert_eq!(r, -0.654321);

        // Move from Flat (0 dB) to +6 dB boost -> clears settled_identity immediately and boosts
        let boost = BiquadCoeffs::design(FilterType::Peaking, 48_000.0, 1000.0, 1.414, 6.0);
        f.set_target(boost);
        assert!(!f.is_settled_identity());
        for _ in 0..4800 {
            let (ol, or) = f.process_stereo(0.2, -0.2);
            assert!(ol.is_finite() && or.is_finite());
        }
        assert!(!f.is_settled_identity());

        // Transition back to 0 dB -> smoothly converges back to settled_identity
        f.set_target(BiquadCoeffs::identity());
        for _ in 0..48_000 {
            let (ol, or) = f.process_stereo(0.15, -0.35);
            assert!(ol.is_finite() && or.is_finite());
        }
        assert!(f.is_settled_identity());
        let (l_end, r_end) = f.process_stereo(0.15, -0.35);
        assert_eq!(l_end, 0.15);
        assert_eq!(r_end, -0.35);
    }
}
