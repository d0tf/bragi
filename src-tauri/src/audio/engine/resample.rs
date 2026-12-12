#[inline]
pub(super) fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
}

#[inline]
pub(super) fn sample_stereo_frame(input: &[f32], ch: usize, frame_idx: usize) -> (f32, f32) {
    let base = frame_idx * ch;
    let l = input[base];
    let r = if ch >= 2 { input[base + 1] } else { l };
    (l, r)
}

/// Convert arbitrary channel layout to interleaved stereo f32 and resample via
/// 4-tap Catmull-Rom cubic interpolation if sample rates differ, writing into `out`.
pub(super) fn convert_and_resample_to_stereo_into(
    input: &[f32],
    src_channels: usize,
    src_rate: u32,
    dst_rate: u32,
    out: &mut Vec<f32>,
) {
    out.clear();
    let ch = src_channels.max(1);
    let src_frames = input.len() / ch;
    if src_frames == 0 {
        return;
    }

    // Fast path: already stereo at matching sample rate (most 48kHz Opus streams on Windows WASAPI)
    if ch == 2 && src_rate == dst_rate {
        out.extend_from_slice(input);
        return;
    }

    if src_rate == dst_rate || src_rate == 0 || dst_rate == 0 {
        out.reserve(src_frames * 2);
        for f in 0..src_frames {
            let (l, r) = sample_stereo_frame(input, ch, f);
            out.push(l);
            out.push(r);
        }
        return;
    }

    let ratio = src_rate as f64 / dst_rate as f64;
    let dst_frames = ((src_frames as f64) / ratio).ceil() as usize;
    out.reserve(dst_frames * 2);
    let last = src_frames.saturating_sub(1);

    for i in 0..dst_frames {
        let src_pos = i as f64 * ratio;
        let idx = (src_pos.floor() as usize).min(last);
        let frac = (src_pos - idx as f64).clamp(0.0, 1.0) as f32;

        let i0 = idx.saturating_sub(1);
        let i1 = idx;
        let i2 = (idx + 1).min(last);
        let i3 = (idx + 2).min(last);

        let (l0, r0) = sample_stereo_frame(input, ch, i0);
        let (l1, r1) = sample_stereo_frame(input, ch, i1);
        let (l2, r2) = sample_stereo_frame(input, ch, i2);
        let (l3, r3) = sample_stereo_frame(input, ch, i3);

        out.push(catmull_rom(l0, l1, l2, l3, frac));
        out.push(catmull_rom(r0, r1, r2, r3, frac));
    }
}

/// Convert arbitrary channel layout to interleaved stereo f32 and resample via
/// 4-tap Catmull-Rom cubic interpolation if sample rates differ.
pub(super) fn convert_and_resample_to_stereo(
    input: &[f32],
    src_channels: usize,
    src_rate: u32,
    dst_rate: u32,
) -> Vec<f32> {
    let mut out = Vec::new();
    convert_and_resample_to_stereo_into(input, src_channels, src_rate, dst_rate, &mut out);
    out
}

/// Preserve queued interleaved stereo PCM across same-rate output switches, or resample
/// it when switching between endpoints with different sample rates.
pub(crate) fn resample_pcm_vec_for_rate_change(
    pcm: Vec<f32>,
    prev_rate: u32,
    new_rate: u32,
) -> Vec<f32> {
    if prev_rate == new_rate || prev_rate == 0 || new_rate == 0 || pcm.is_empty() {
        return pcm;
    }
    convert_and_resample_to_stereo(&pcm, 2, prev_rate, new_rate)
}
