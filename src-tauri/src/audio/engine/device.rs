use super::SharedAudioPipe;
use crate::audio::dsp::equalizer::EqualizerDsp;
use crate::config::EqualizerConfig;
use crate::models::AudioOutputDevice;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(super) const MAX_OUTPUT_REBUILD_ATTEMPTS: u32 = 5;
pub(super) const OUTPUT_REBUILD_BACKOFF: Duration = Duration::from_millis(500);

pub(super) struct OutputRecoveryTracker {
    failed_attempts: u32,
    last_attempt: Option<Instant>,
    exhausted_notified: bool,
}

impl OutputRecoveryTracker {
    pub(super) fn new() -> Self {
        Self {
            failed_attempts: 0,
            last_attempt: None,
            exhausted_notified: false,
        }
    }

    pub(super) fn can_attempt_at(&self, now: Instant) -> bool {
        if self.failed_attempts >= MAX_OUTPUT_REBUILD_ATTEMPTS {
            return false;
        }
        match self.last_attempt {
            None => true,
            Some(last) => now.saturating_duration_since(last) >= OUTPUT_REBUILD_BACKOFF,
        }
    }

    pub(super) fn record_failure(&mut self, now: Instant) -> bool {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        self.last_attempt = Some(now);
        if self.failed_attempts >= MAX_OUTPUT_REBUILD_ATTEMPTS && !self.exhausted_notified {
            self.exhausted_notified = true;
            true
        } else {
            false
        }
    }

    pub(super) fn record_success(&mut self) {
        self.reset();
    }

    pub(super) fn reset(&mut self) {
        self.failed_attempts = 0;
        self.last_attempt = None;
        self.exhausted_notified = false;
    }
}

pub(crate) fn select_output_device_index(
    preferred: Option<&str>,
    available_names: &[String],
) -> Option<usize> {
    let target = preferred?.trim();
    if target.is_empty() {
        return None;
    }
    if let Some(idx) = available_names
        .iter()
        .position(|name| name.trim() == target)
    {
        return Some(idx);
    }
    available_names
        .iter()
        .position(|name| name.trim().eq_ignore_ascii_case(target))
}

pub(super) fn dedup_and_sort_output_devices(
    entries: impl IntoIterator<Item = (String, bool)>,
) -> Vec<AudioOutputDevice> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<AudioOutputDevice> = Vec::new();
    for (raw_name, is_default) in entries {
        let name = raw_name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        if let Some(&idx) = seen.get(&name) {
            out[idx].is_default |= is_default;
        } else {
            seen.insert(name.clone(), out.len());
            out.push(AudioOutputDevice { name, is_default });
        }
    }
    out.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

pub fn list_output_devices() -> Vec<AudioOutputDevice> {
    let host = cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| d.description().ok())
        .map(|d| d.name().trim().to_string());
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let entries = devices.filter_map(|dev| {
        let name = dev.description().ok()?.name().trim().to_string();
        let is_default = default_name.as_deref() == Some(name.as_str());
        Some((name, is_default))
    });
    dedup_and_sort_output_devices(entries)
}

pub(super) fn find_preferred_output_device(
    host: &cpal::Host,
    preferred_device: Option<&str>,
) -> Option<(String, cpal::Device)> {
    let target_name = preferred_device.map(str::trim).filter(|s| !s.is_empty())?;
    if let Ok(devices) = host.output_devices() {
        let mut candidates: Vec<(String, cpal::Device)> = Vec::new();
        for dev in devices {
            if let Ok(desc) = dev.description() {
                candidates.push((desc.name().trim().to_string(), dev));
            }
        }
        let names: Vec<String> = candidates.iter().map(|(n, _)| n.clone()).collect();
        if let Some(idx) = select_output_device_index(Some(target_name), &names) {
            return Some(candidates.swap_remove(idx));
        }
    }
    tracing::info!(
        "Preferred audio output device {:?} unavailable; falling back to system default",
        target_name
    );
    None
}

pub(super) fn default_output_device_with_name(host: &cpal::Host) -> Option<(String, cpal::Device)> {
    let dev = host.default_output_device()?;
    let name = dev
        .description()
        .ok()
        .map(|d| d.name().trim().to_string())
        .unwrap_or_default();
    Some((name, dev))
}

pub(super) fn open_with_default_fallback<D, T, F>(
    preferred: Option<(String, D)>,
    default_device_fn: impl FnOnce() -> Option<(String, D)>,
    mut open_fn: F,
) -> Result<(T, bool), String>
where
    F: FnMut(D) -> Result<T, String>,
{
    if let Some((pref_name, pref_dev)) = preferred {
        match open_fn(pref_dev) {
            Ok(opened) => return Ok((opened, false)),
            Err(pref_err) => {
                if let Some((def_name, def_dev)) = default_device_fn() {
                    let same_device = !pref_name.trim().is_empty()
                        && def_name.trim().eq_ignore_ascii_case(pref_name.trim());
                    if !same_device {
                        tracing::warn!(
                            "Preferred audio output device {:?} failed to open ({pref_err}); falling back to system default {:?}",
                            pref_name,
                            def_name
                        );
                        return open_fn(def_dev).map(|opened| (opened, true));
                    }
                }
                return Err(pref_err);
            }
        }
    }

    let (_, def_dev) =
        default_device_fn().ok_or_else(|| "No audio output device found".to_string())?;
    open_fn(def_dev).map(|opened| (opened, false))
}

pub(super) fn open_output_stream(
    pipe: &Arc<SharedAudioPipe>,
    stream_error: &Arc<AtomicBool>,
    preferred_device: Option<&str>,
    eq_cfg: &EqualizerConfig,
) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let preferred = find_preferred_output_device(&host, preferred_device);
    pipe.clear_pending_eq();
    pipe.eq_reset_pending.store(false, Ordering::Release);
    pipe.pcm.set_consumer_attached(true);
    let res = open_with_default_fallback(
        preferred,
        || default_output_device_with_name(&host),
        |dev| open_stream_on_device(&dev, pipe, stream_error, eq_cfg),
    )
    .map(|(res, _used_fallback)| res);
    if res.is_err() {
        pipe.pcm.set_consumer_attached(false);
    }
    res
}

pub(super) fn open_stream_on_device(
    device: &cpal::Device,
    pipe: &Arc<SharedAudioPipe>,
    stream_error: &Arc<AtomicBool>,
    eq_cfg: &EqualizerConfig,
) -> Result<(cpal::Stream, u32), String> {
    let supported_cfg = device
        .default_output_config()
        .map_err(|e| format!("Failed to query audio output config: {e}"))?;

    let out_sample_rate = supported_cfg.sample_rate();
    let out_channels = supported_cfg.channels() as usize;

    let pipe_cb = Arc::clone(pipe);
    let err_flag = Arc::clone(stream_error);
    let smooth_vol_alpha = 1.0 - (-1.0 / (0.012 * out_sample_rate.max(1) as f64)).exp();
    let mut current_gain = pipe_cb.target_gain();
    let mut eq = EqualizerDsp::new(out_sample_rate as f64, eq_cfg);

    let stream_config: cpal::StreamConfig = supported_cfg.into();
    let stream = device
        .build_output_stream(
            stream_config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let (mut head, tail) = pipe_cb.pcm.sync_consumer();
                let playing = pipe_cb.is_playing.load(Ordering::Relaxed);
                if !playing {
                    pipe_cb.pcm.commit_consumer_head(head);
                    data.fill(0.0);
                    return;
                }

                if pipe_cb.eq_reset_pending.swap(false, Ordering::AcqRel) {
                    eq.reset_state();
                }
                let _ = pipe_cb.try_apply_pending_eq(&mut eq);

                let target_gain = pipe_cb.target_gain();
                let frames = data.len() / out_channels.max(1);
                let mut consumed_frames = 0u64;

                for frame_idx in 0..frames {
                    let (raw_l, raw_r) =
                        if let Some(pair) = pipe_cb.pcm.pop_stereo_frame(&mut head, tail) {
                            consumed_frames += 1;
                            pair
                        } else {
                            (0.0, 0.0)
                        };

                    current_gain += (target_gain - current_gain) * smooth_vol_alpha;
                    let (eq_l, eq_r) = eq.process_stereo(raw_l, raw_r);
                    let out_l = (eq_l as f64 * current_gain).clamp(-1.0, 1.0) as f32;
                    let out_r = (eq_r as f64 * current_gain).clamp(-1.0, 1.0) as f32;

                    let base = frame_idx * out_channels;
                    if out_channels == 1 {
                        data[base] = (out_l + out_r) * 0.5;
                    } else {
                        data[base] = out_l;
                        data[base + 1] = out_r;
                        for ch in 2..out_channels {
                            data[base + ch] = 0.0;
                        }
                    }
                }

                pipe_cb.pcm.commit_consumer_head(head);
                if consumed_frames > 0 {
                    pipe_cb
                        .samples_played
                        .fetch_add(consumed_frames, Ordering::Relaxed);
                }
            },
            move |err| {
                tracing::warn!("CPAL audio output error (scheduling device recovery): {err}");
                err_flag.store(true, Ordering::Release);
            },
            None,
        )
        .map_err(|e| format!("Failed to start Windows audio output: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;

    Ok((stream, out_sample_rate))
}
