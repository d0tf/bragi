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

    /// Robert Bristow-Johnson Audio EQ Cookbook formulas in f64 precision.
    pub fn design(
        filter_type: FilterType,
        sample_rate: f64,
        freq_hz: f64,
        q: f64,
        gain_db: f64,
    ) -> Self {
        if gain_db.abs() < 1e-4 || sample_rate <= 0.0 {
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

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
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
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl SmoothStereoBiquad {
    pub fn new(sample_rate: f64) -> Self {
        // ~15ms exponential smoothing time constant
        let smooth_alpha = 1.0 - (-1.0 / (0.015 * sample_rate.max(8000.0))).exp();
        Self {
            current: BiquadCoeffs::identity(),
            target: BiquadCoeffs::identity(),
            smooth_alpha,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
        }
    }

    pub fn set_target(&mut self, coeffs: BiquadCoeffs) {
        self.target = coeffs;
    }

    pub fn snap_to_target(&mut self) {
        self.current = self.target;
    }

    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline]
    pub fn process_stereo(&mut self, left: f64, right: f64) -> (f64, f64) {
        let a = self.smooth_alpha;
        self.current.b0 += (self.target.b0 - self.current.b0) * a;
        self.current.b1 += (self.target.b1 - self.current.b1) * a;
        self.current.b2 += (self.target.b2 - self.current.b2) * a;
        self.current.a1 += (self.target.a1 - self.current.a1) * a;
        self.current.a2 += (self.target.a2 - self.current.a2) * a;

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
}
