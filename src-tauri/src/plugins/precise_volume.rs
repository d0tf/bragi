/// Convert UI volume percentage (0.0..=100.0) into linear DSP gain (0.0..=1.0).
/// When `exponential_curve` is enabled, applies a perceptual quadratic/log-like curve
/// so low volumes (1%–20%) have fine, comfortable control at night.
pub fn volume_percent_to_gain(percent: f32, exponential_curve: bool) -> f32 {
    if !percent.is_finite() {
        return 0.0;
    }
    let clamped = (percent / 100.0).clamp(0.0, 1.0);
    if clamped <= 0.0001 {
        return 0.0;
    }
    if exponential_curve {
        // Perceptual loudness curve: smooth power law (x^2.1) gives ~-38dB at 15% and 0dB at 100%
        clamped.powf(2.1)
    } else {
        clamped
    }
}

/// Adjust volume by `delta_steps * step_percent`, clamped to 0..=100 and rounded to 1 decimal place.
pub fn step_volume(current_percent: f32, step_percent: f32, increase: bool) -> f32 {
    let current = if current_percent.is_finite() {
        current_percent
    } else {
        0.0
    };
    let step = if step_percent.is_finite() {
        step_percent
    } else {
        2.0
    }
    .clamp(0.5, 25.0);
    let next = if increase {
        current + step
    } else {
        current - step
    };
    (next.clamp(0.0, 100.0) * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perceptual_curve_bounds_and_monotonicity() {
        assert_eq!(volume_percent_to_gain(0.0, true), 0.0);
        assert!((volume_percent_to_gain(100.0, true) - 1.0).abs() < 1e-6);

        let mut prev = 0.0;
        for p in 1..=100 {
            let g = volume_percent_to_gain(p as f32, true);
            assert!(g > prev, "gain must strictly increase at {p}%");
            prev = g;
        }
        // Low volume should be quieter than linear
        assert!(volume_percent_to_gain(20.0, true) < volume_percent_to_gain(20.0, false));
    }

    #[test]
    fn step_volume_clamps_properly() {
        assert_eq!(step_volume(99.0, 2.5, true), 100.0);
        assert_eq!(step_volume(1.0, 2.5, false), 0.0);
        assert_eq!(step_volume(50.0, 1.0, true), 51.0);
    }

    #[test]
    fn non_finite_volume_inputs_never_return_nan() {
        assert_eq!(volume_percent_to_gain(f32::NAN, true), 0.0);
        assert_eq!(volume_percent_to_gain(f32::NAN, false), 0.0);
        assert_eq!(volume_percent_to_gain(f32::INFINITY, true), 0.0);
        assert_eq!(volume_percent_to_gain(f32::NEG_INFINITY, false), 0.0);

        let r1 = step_volume(f32::NAN, 2.0, true);
        assert!(r1.is_finite() && r1 == 2.0);
        let r2 = step_volume(50.0, f32::NAN, true);
        assert!(r2.is_finite() && r2 == 52.0);
        let r3 = step_volume(f32::INFINITY, f32::NEG_INFINITY, false);
        assert!(r3.is_finite() && r3 == 0.0);
    }

    #[test]
    fn linear_volume_curve_maps_percent_linearly_and_clamps_bounds() {
        assert_eq!(volume_percent_to_gain(0.0, false), 0.0);
        assert_eq!(volume_percent_to_gain(0.005, false), 0.0);
        assert_eq!(volume_percent_to_gain(-15.0, false), 0.0);
        assert!((volume_percent_to_gain(20.0, false) - 0.2).abs() < 1e-6);
        assert!((volume_percent_to_gain(50.0, false) - 0.5).abs() < 1e-6);
        assert!((volume_percent_to_gain(100.0, false) - 1.0).abs() < 1e-6);
        assert!((volume_percent_to_gain(140.0, false) - 1.0).abs() < 1e-6);

        for p in 1..=100 {
            let g = volume_percent_to_gain(p as f32, false);
            assert!(
                (g - (p as f32 / 100.0)).abs() < 1e-6,
                "linear curve mismatch at {p}%: {g}"
            );
        }

        // Step clamping (< 0.5 -> 0.5, > 25.0 -> 25.0)
        assert_eq!(step_volume(10.0, 0.1, true), 10.5);
        assert_eq!(step_volume(10.0, 50.0, true), 35.0);
    }
}
