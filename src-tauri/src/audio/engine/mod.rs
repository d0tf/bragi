mod decoder;
mod device;
mod loop_runner;
mod resample;

use crate::audio::dsp::equalizer::EqualizerDsp;
use crate::config::EqualizerConfig;
use crate::models::{ResolvedAudioStream, SponsorSegment, SponsorSkipEvent};
use loop_runner::MAX_PCM_BUFFER_SAMPLES;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

pub use device::list_output_devices;
#[cfg(test)]
pub(crate) use device::select_output_device_index;
#[cfg(test)]
pub(crate) use resample::resample_pcm_vec_for_rate_change;

#[derive(Debug, Clone)]
pub enum AudioCommand {
    Load {
        generation: u64,
        stream: ResolvedAudioStream,
        local_path: Option<std::path::PathBuf>,
        start_secs: f64,
        auto_play: bool,
    },
    Play,
    Pause,
    Stop,
    Seek(f64),
    SetVolume {
        volume_percent: f32,
        exponential: bool,
        muted: bool,
    },
    SetLoudnessNormalization(bool),
    SetOutputDevice(Option<String>),
    UpdateEq(EqualizerConfig),
    SetSponsorSegments {
        generation: u64,
        segments: Vec<SponsorSegment>,
    },
    UndoSponsorSkip {
        uuid: String,
        seek_to_secs: f64,
    },
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    Position {
        generation: u64,
        position_secs: f64,
        duration_secs: f64,
        is_playing: bool,
        is_buffering: bool,
    },
    TrackEnded {
        generation: u64,
    },
    SponsorSkipped(SponsorSkipEvent),
    Error {
        generation: u64,
        message: String,
        recoverable_position_secs: Option<f64>,
    },
}

/// Convert YouTube's `loudnessDb` (dB relative to YouTube's -14 LUFS target;
/// positive = track is louder than target) into a bounded linear gain multiplier.
/// Returns `1.0` when disabled, missing, or non-finite.
pub(crate) fn compute_loudness_gain(enabled: bool, loudness_db: Option<f32>) -> f64 {
    if !enabled {
        return 1.0;
    }
    let Some(db) = loudness_db.filter(|v| v.is_finite()) else {
        return 1.0;
    };
    // Attenuate loud tracks up to -12 dB; allow gentle boost up to +4 dB for quiet tracks
    // (output sample clamping prevents harsh digital clipping).
    let delta_db = (-(db as f64)).clamp(-12.0, 4.0);
    10.0_f64.powf(delta_db / 20.0)
}

pub(crate) fn compute_effective_gain(
    base_volume_gain: f64,
    loudness_norm_enabled: bool,
    active_loudness_db: Option<f32>,
) -> f64 {
    (base_volume_gain * compute_loudness_gain(loudness_norm_enabled, active_loudness_db))
        .clamp(0.0, 2.0)
}

#[inline]
pub(super) fn is_generation_current(latest_generation: &AtomicU64, generation: u64) -> bool {
    latest_generation.load(Ordering::SeqCst) == generation
}

pub struct AudioEngineInit {
    pub http: reqwest::Client,
    pub runtime: tokio::runtime::Handle,
    pub initial_eq: EqualizerConfig,
    pub initial_volume: f32,
    pub initial_exp: bool,
    pub initial_loudness_norm: bool,
    pub initial_output_device: Option<String>,
    pub latest_generation: Arc<AtomicU64>,
}

pub(super) struct SpscPcmRing {
    buf: Box<[AtomicU32]>,
    capacity: usize,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
    discard_before: AtomicUsize,
    consumer_attached: AtomicBool,
}

impl SpscPcmRing {
    pub(super) fn new(min_capacity: usize) -> Self {
        let capacity = min_capacity.max(2).next_power_of_two();
        let buf: Vec<AtomicU32> = (0..capacity).map(|_| AtomicU32::new(0)).collect();
        Self {
            buf: buf.into_boxed_slice(),
            capacity,
            mask: capacity - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            discard_before: AtomicUsize::new(0),
            consumer_attached: AtomicBool::new(false),
        }
    }

    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }

    pub(super) fn set_consumer_attached(&self, attached: bool) {
        self.consumer_attached.store(attached, Ordering::Release);
    }

    pub(super) fn len(&self) -> usize {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let d = self.discard_before.load(Ordering::Relaxed);
        t.wrapping_sub(h).min(t.wrapping_sub(d))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn push_slice(&self, samples: &[f32]) -> usize {
        if samples.is_empty() {
            return 0;
        }
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let used = t.wrapping_sub(h);
        let free = self.capacity.saturating_sub(used);
        let to_write = samples.len().min(free);
        if to_write == 0 {
            return 0;
        }
        for (i, &sample) in samples[..to_write].iter().enumerate() {
            self.buf[t.wrapping_add(i) & self.mask].store(sample.to_bits(), Ordering::Relaxed);
        }
        let new_t = t.wrapping_add(to_write);
        let d = self.discard_before.load(Ordering::Relaxed);
        if new_t.wrapping_sub(d) > self.capacity {
            self.discard_before
                .store(new_t.wrapping_sub(self.capacity), Ordering::Release);
        }
        self.tail.store(new_t, Ordering::Release);
        to_write
    }

    pub(super) fn clear_from_producer(&self) {
        let t = self.tail.load(Ordering::Relaxed);
        self.discard_before.store(t, Ordering::Release);
        if !self.consumer_attached.load(Ordering::Acquire) {
            self.head.store(t, Ordering::Release);
        }
    }

    pub(super) fn clear_detached(&self) {
        let t = self.tail.load(Ordering::Acquire);
        self.discard_before.store(t, Ordering::Release);
        self.head.store(t, Ordering::Release);
    }

    pub(super) fn drain_to_vec(&self) -> Vec<f32> {
        let t = self.tail.load(Ordering::Acquire);
        let mut h = self.head.load(Ordering::Acquire);
        let d = self.discard_before.load(Ordering::Acquire);
        if t.wrapping_sub(h) > t.wrapping_sub(d) {
            h = d;
        }
        let count = t.wrapping_sub(h);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            out.push(f32::from_bits(
                self.buf[h.wrapping_add(i) & self.mask].load(Ordering::Relaxed),
            ));
        }
        self.head.store(t, Ordering::Release);
        self.discard_before.store(t, Ordering::Release);
        out
    }

    #[inline]
    pub(super) fn sync_consumer(&self) -> (usize, usize) {
        let t = self.tail.load(Ordering::Acquire);
        let mut h = self.head.load(Ordering::Relaxed);
        let d = self.discard_before.load(Ordering::Acquire);
        if t.wrapping_sub(h) > t.wrapping_sub(d) {
            h = d;
        }
        (h, t)
    }

    #[inline]
    pub(super) fn pop_stereo_frame(&self, head: &mut usize, tail: usize) -> Option<(f32, f32)> {
        if tail.wrapping_sub(*head) < 2 {
            return None;
        }
        let l = f32::from_bits(self.buf[*head & self.mask].load(Ordering::Relaxed));
        let r = f32::from_bits(self.buf[head.wrapping_add(1) & self.mask].load(Ordering::Relaxed));
        *head = head.wrapping_add(2);
        Some((l, r))
    }

    #[inline]
    pub(super) fn commit_consumer_head(&self, head: usize) {
        self.head.store(head, Ordering::Release);
    }
}

pub(super) struct SharedAudioPipe {
    pub(super) pcm: SpscPcmRing,
    pending_eq_cfg: Mutex<Option<EqualizerConfig>>,
    eq_dirty: AtomicBool,
    eq_reset_pending: AtomicBool,
    pub(super) is_playing: AtomicBool,
    target_gain_bits: AtomicU64,
    pub(super) samples_played: AtomicU64,
    pub(super) output_sample_rate: AtomicU32,
}

impl SharedAudioPipe {
    pub(super) fn new(default_sample_rate: u32, initial_gain: f64) -> Self {
        Self {
            pcm: SpscPcmRing::new(MAX_PCM_BUFFER_SAMPLES),
            pending_eq_cfg: Mutex::new(None),
            eq_dirty: AtomicBool::new(false),
            eq_reset_pending: AtomicBool::new(false),
            is_playing: AtomicBool::new(false),
            target_gain_bits: AtomicU64::new(initial_gain.to_bits()),
            samples_played: AtomicU64::new(0),
            output_sample_rate: AtomicU32::new(default_sample_rate),
        }
    }

    pub(super) fn set_target_gain(&self, gain: f64) {
        self.target_gain_bits
            .store(gain.to_bits(), Ordering::Relaxed);
    }

    pub(super) fn target_gain(&self) -> f64 {
        f64::from_bits(self.target_gain_bits.load(Ordering::Relaxed))
    }

    pub(super) fn request_eq_update(&self, cfg: EqualizerConfig) {
        let mut slot = self.pending_eq_cfg.lock();
        *slot = Some(cfg);
        self.eq_dirty.store(true, Ordering::Release);
    }

    pub(super) fn clear_pending_eq(&self) {
        let mut slot = self.pending_eq_cfg.lock();
        *slot = None;
        self.eq_dirty.store(false, Ordering::Release);
    }

    #[inline]
    pub(super) fn try_apply_pending_eq(&self, eq: &mut EqualizerDsp) -> bool {
        if !self.eq_dirty.load(Ordering::Acquire) {
            return false;
        }
        let Some(mut slot) = self.pending_eq_cfg.try_lock() else {
            return false;
        };
        let cfg = slot.take();
        self.eq_dirty.store(false, Ordering::Release);
        drop(slot);
        if let Some(cfg) = cfg {
            eq.apply_config(&cfg, false);
            true
        } else {
            false
        }
    }

    pub(super) fn clear_playback_state(&self) {
        self.is_playing.store(false, Ordering::Relaxed);
        self.pcm.clear_from_producer();
        self.eq_reset_pending.store(true, Ordering::Release);
        self.samples_played.store(0, Ordering::Relaxed);
    }
}

pub struct AudioEngineHandle {
    cmd_tx: mpsc::Sender<AudioCommand>,
}

impl AudioEngineHandle {
    pub fn spawn(init: AudioEngineInit, event_cb: impl Fn(AudioEvent) + Send + 'static) -> Self {
        Self::spawn_with_settings(init, false, event_cb)
    }

    #[cfg(test)]
    pub(crate) fn spawn_headless(
        init: AudioEngineInit,
        event_cb: impl Fn(AudioEvent) + Send + 'static,
    ) -> Self {
        Self::spawn_with_settings(init, true, event_cb)
    }

    fn spawn_with_settings(
        init: AudioEngineInit,
        headless: bool,
        event_cb: impl Fn(AudioEvent) + Send + 'static,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        thread::Builder::new()
            .name("bragi-audio-engine".into())
            .spawn(move || {
                loop_runner::run_audio_thread(init, headless, cmd_rx, event_cb);
            })
            .expect("failed to spawn audio engine thread");

        Self { cmd_tx }
    }

    pub fn send(&self, cmd: AudioCommand) {
        let _ = self.cmd_tx.send(cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::decoder::{
        ActiveDecoder, DecoderContext, OpenSeekPolicy, SeekOutcome, build_codec_registry,
        is_seek_target_at_track_end, open_active_decoder, secs_to_time,
        seek_or_reopen_active_decoder,
    };
    use super::device::{
        MAX_OUTPUT_REBUILD_ATTEMPTS, OutputRecoveryTracker, dedup_and_sort_output_devices,
        open_with_default_fallback,
    };
    use super::loop_runner::{
        apply_play_without_rewind, find_pending_sponsor_skip, should_abort_on_error,
        should_emit_track_ended,
    };
    use super::resample::convert_and_resample_to_stereo;
    use super::*;
    use crate::models::AudioOutputDevice;
    use std::collections::HashSet;
    use std::time::{Duration, Instant};
    use symphonia::core::formats::{SeekMode, SeekTo};

    #[test]
    fn secs_to_time_clamps_negative_and_splits_nanos() {
        assert_eq!(secs_to_time(-5.0).parts(), (0, 0));
        assert_eq!(secs_to_time(12.5).parts(), (12, 500_000_000));
    }

    #[test]
    fn track_ended_emits_only_once_until_rewound() {
        // Still decoding / not at EOF
        assert!(!should_emit_track_ended(true, false, false, 0));
        // At EOF while paused -> NEVER emit TrackEnded (BUG-02)
        assert!(!should_emit_track_ended(false, true, false, 0));
        assert!(!should_emit_track_ended(false, true, false, 63));
        // At EOF while playing, but buffered PCM samples have not yet drained below threshold
        assert!(!should_emit_track_ended(true, true, false, 64));
        assert!(!should_emit_track_ended(true, true, false, 128));
        // At EOF while playing and queue drained below threshold -> emit TrackEnded once
        assert!(should_emit_track_ended(true, true, false, 63));
        assert!(should_emit_track_ended(true, true, false, 0));
        // Already emitted -> stay silent while parked at EOF
        assert!(!should_emit_track_ended(true, true, true, 0));
        // After rewind (ended_emitted=false, eof_reached=false) and reaching EOF again
        assert!(!should_emit_track_ended(true, false, false, 0));
        assert!(should_emit_track_ended(true, true, false, 0));
    }

    #[test]
    fn play_without_active_decoder_leaves_is_playing_false() {
        let pipe = SharedAudioPipe::new(48_000, 1.0);
        let active: Option<ActiveDecoder> = None;
        apply_play_without_rewind(&active, &pipe);
        assert!(
            !pipe.is_playing.load(Ordering::Relaxed),
            "AudioCommand::Play with no active decoder must leave is_playing false"
        );
    }

    #[test]
    fn error_abort_threshold_separates_io_and_corrupt_packets() {
        assert!(!should_abort_on_error(true, 2));
        assert!(should_abort_on_error(true, 3));
        assert!(loop_runner::should_abort_on_io_error(
            std::io::ErrorKind::PermissionDenied,
            1
        ));
        assert!(!loop_runner::should_abort_on_io_error(
            std::io::ErrorKind::TimedOut,
            1
        ));
        assert!(loop_runner::should_abort_on_io_error(
            std::io::ErrorKind::TimedOut,
            3
        ));
        assert!(!should_abort_on_error(false, 15));
        assert!(should_abort_on_error(false, 16));
    }

    #[test]
    fn pcm_refill_target_scales_with_output_sample_rate_and_respects_ring_cap() {
        let cap = SpscPcmRing::new(MAX_PCM_BUFFER_SAMPLES).capacity();
        assert_eq!(cap, 1_048_576);
        assert_eq!(
            loop_runner::pcm_refill_target_samples(44_100, cap),
            44_100 * 2 * 4
        );
        assert_eq!(
            loop_runner::pcm_refill_target_samples(48_000, cap),
            48_000 * 2 * 4
        );
        assert_eq!(
            loop_runner::pcm_refill_target_samples(96_000, cap),
            96_000 * 2 * 4
        );
        // 192 kHz 4s stereo (1,536,000) is safely capped at 75% of ring capacity (786,432)
        assert_eq!(
            loop_runner::pcm_refill_target_samples(192_000, cap),
            (cap / 4) * 3
        );
    }

    #[test]
    fn convert_and_resample_mono_to_stereo_duplicates_channel() {
        let out = convert_and_resample_to_stereo(&[0.25, -0.5], 1, 48_000, 48_000);
        assert_eq!(out, vec![0.25, 0.25, -0.5, -0.5]);
    }

    #[test]
    fn convert_and_resample_44100_to_48000_preserves_length_ratio() {
        let input: Vec<f32> = (0..441)
            .flat_map(|i| {
                let sample = (i as f32 / 441.0).sin();
                [sample, -sample]
            })
            .collect();
        assert_eq!(input.len(), 882);

        let out = convert_and_resample_to_stereo(&input, 2, 44_100, 48_000);
        assert_eq!(out.len() % 2, 0);
        let out_frames = out.len() / 2;
        assert!(
            (478..=482).contains(&out_frames),
            "expected output frames in 478..=482, got {out_frames}"
        );
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn output_recovery_tracker_enforces_backoff_and_max_attempts() {
        let mut tracker = OutputRecoveryTracker::new();
        let t0 = Instant::now();

        assert!(tracker.can_attempt_at(t0));

        // 1st failure: not exhausted yet, enforces 500ms backoff
        assert!(!tracker.record_failure(t0));
        assert!(!tracker.can_attempt_at(t0 + Duration::from_millis(100)));
        assert!(tracker.can_attempt_at(t0 + Duration::from_millis(500)));

        // Exhaust attempts 2..=4 (still not exhausted)
        for attempt in 2..MAX_OUTPUT_REBUILD_ATTEMPTS {
            let t = t0 + Duration::from_millis(500 * u64::from(attempt));
            assert!(tracker.can_attempt_at(t));
            assert!(!tracker.record_failure(t));
        }

        // 5th failure hits MAX_OUTPUT_REBUILD_ATTEMPTS -> notifies exactly once
        let t_final = t0 + Duration::from_millis(500 * u64::from(MAX_OUTPUT_REBUILD_ATTEMPTS));
        assert!(tracker.can_attempt_at(t_final));
        assert!(tracker.record_failure(t_final));

        // Exhausted: no further attempts even well past backoff, and no duplicate notification
        let t_later = t_final + Duration::from_secs(10);
        assert!(!tracker.can_attempt_at(t_later));
        assert!(!tracker.record_failure(t_later));

        // Reset (e.g., on Load / Play) restores recovery eligibility
        tracker.reset();
        assert!(tracker.can_attempt_at(t_later));
    }

    #[test]
    fn cubic_resampler_preserves_dc_and_smooth_sine_accuracy() {
        // 1. Constant DC signal (0.5, -0.25) resampled 44.1 kHz -> 48 kHz
        let dc_input: Vec<f32> = (0..256).flat_map(|_| [0.5_f32, -0.25_f32]).collect();
        let dc_out = convert_and_resample_to_stereo(&dc_input, 2, 44_100, 48_000);
        assert!(!dc_out.is_empty());
        let (dc_frames, rem) = dc_out.as_chunks::<2>();
        assert!(rem.is_empty());
        for frame in dc_frames {
            assert!(
                (frame[0] - 0.5).abs() < 1e-5,
                "left DC drift: got {}",
                frame[0]
            );
            assert!(
                (frame[1] + 0.25).abs() < 1e-5,
                "right DC drift: got {}",
                frame[1]
            );
        }

        // 2. 1 kHz stereo sine wave (441 frames @ 44.1 kHz -> 48 kHz)
        let sine_input: Vec<f32> = (0..441)
            .flat_map(|i| {
                let sample = (std::f64::consts::TAU * 1_000.0 * i as f64 / 44_100.0).sin() as f32;
                [sample, -sample]
            })
            .collect();
        let sine_out = convert_and_resample_to_stereo(&sine_input, 2, 44_100, 48_000);
        let out_frames = sine_out.len() / 2;
        assert!(out_frames > 16);

        let mut sq_err_sum = 0.0_f64;
        let mut count = 0usize;
        for i in 4..(out_frames - 4) {
            let expected = (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin();
            let err_l = sine_out[i * 2] as f64 - expected;
            let err_r = sine_out[i * 2 + 1] as f64 - (-expected);
            sq_err_sum += err_l * err_l + err_r * err_r;
            count += 2;
        }
        let rms_err = (sq_err_sum / count as f64).sqrt();
        assert!(
            rms_err < 0.002,
            "expected cubic resampler RMS error < 0.002, got {rms_err}"
        );
    }

    #[tokio::test]
    async fn stale_load_command_is_skipped_without_emitting_events() {
        let latest_generation = Arc::new(AtomicU64::new(5));
        let (evt_tx, evt_rx) = mpsc::channel::<AudioEvent>();

        let engine = AudioEngineHandle::spawn_headless(
            AudioEngineInit {
                http: reqwest::Client::new(),
                runtime: tokio::runtime::Handle::current(),
                initial_eq: EqualizerConfig::default(),
                initial_volume: 80.0,
                initial_exp: true,
                initial_loudness_norm: false,
                initial_output_device: None,
                latest_generation: Arc::clone(&latest_generation),
            },
            move |evt| {
                let _ = evt_tx.send(evt);
            },
        );

        let dummy_stream = ResolvedAudioStream {
            url: String::new(),
            mime_type: "audio/webm".into(),
            content_length: 0,
            duration_secs: 180.0,
            user_agent: None,
            loudness_db: None,
            info: crate::models::AudioStreamInfo {
                itag: 251,
                codec: "opus".into(),
                bitrate_kbps: 128,
                sample_rate: 48_000,
                quality_label: "Opus 128 kbps".into(),
                source: "cache".into(),
            },
        };

        let missing_path = std::env::temp_dir().join(format!(
            "bragi-nonexistent-stale-load-{}.webm",
            std::process::id()
        ));

        // 1. Send stale Loads (generation 2 and 4 while latest_generation == 5)
        engine.send(AudioCommand::Load {
            generation: 2,
            stream: dummy_stream.clone(),
            local_path: Some(missing_path.clone()),
            start_secs: 0.0,
            auto_play: true,
        });
        engine.send(AudioCommand::Load {
            generation: 4,
            stream: dummy_stream.clone(),
            local_path: Some(missing_path.clone()),
            start_secs: 0.0,
            auto_play: true,
        });

        // 2. Send a current-generation Load (generation 5) so we can deterministically observe
        //    that the audio thread drained the queue past the stale Loads.
        engine.send(AudioCommand::Load {
            generation: 5,
            stream: dummy_stream,
            local_path: Some(missing_path),
            start_secs: 0.0,
            auto_play: true,
        });

        let mut observed_gens: Vec<u64> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            match evt_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(AudioEvent::Position { generation, .. })
                | Ok(AudioEvent::TrackEnded { generation })
                | Ok(AudioEvent::Error { generation, .. }) => {
                    if generation != 0 {
                        observed_gens.push(generation);
                        if observed_gens.iter().filter(|&&g| g == 5).count() >= 2 {
                            break;
                        }
                    }
                }
                Ok(AudioEvent::SponsorSkipped(_)) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        drop(engine);

        assert!(
            observed_gens.contains(&5),
            "expected current generation 5 events to be emitted, got {observed_gens:?}"
        );
        assert!(
            !observed_gens.contains(&2) && !observed_gens.contains(&4),
            "stale generations must never emit audio events, got {observed_gens:?}"
        );
    }

    fn ebml_element(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(id.len() + 2 + payload.len());
        out.extend_from_slice(id);
        let len = payload.len();
        if len < 0x7F {
            out.push(0x80 | (len as u8));
        } else {
            assert!(len < 0x3FFF, "test EBML payload too large");
            out.push(0x40 | ((len >> 8) as u8));
            out.push((len & 0xFF) as u8);
        }
        out.extend_from_slice(payload);
        out
    }

    /// Build a minimal valid WebM (Matroska EBML) file containing two 20ms stereo Opus frames.
    fn build_minimal_webm_opus_bytes() -> Vec<u8> {
        let mut ebml_body = Vec::new();
        ebml_body.extend(ebml_element(&[0x42, 0x86], &[1])); // EBMLVersion
        ebml_body.extend(ebml_element(&[0x42, 0xF7], &[1])); // EBMLReadVersion
        ebml_body.extend(ebml_element(&[0x42, 0xF2], &[4])); // EBMLMaxIDLength
        ebml_body.extend(ebml_element(&[0x42, 0xF3], &[8])); // EBMLMaxSizeLength
        ebml_body.extend(ebml_element(&[0x42, 0x82], b"webm")); // DocType
        ebml_body.extend(ebml_element(&[0x42, 0x87], &[2])); // DocTypeVersion
        ebml_body.extend(ebml_element(&[0x42, 0x85], &[2])); // DocTypeReadVersion
        let ebml_header = ebml_element(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_body);

        let mut info_body = Vec::new();
        info_body.extend(ebml_element(
            &[0x2A, 0xD7, 0xB1],
            &1_000_000u32.to_be_bytes(),
        )); // TimestampScale = 1ms
        info_body.extend(ebml_element(&[0x4D, 0x80], b"bragi-test")); // MuxingApp
        info_body.extend(ebml_element(&[0x57, 0x41], b"bragi-test")); // WritingApp
        info_body.extend(ebml_element(&[0x44, 0x89], &40.0_f64.to_be_bytes())); // Duration = 40ms
        let info = ebml_element(&[0x15, 0x49, 0xA9, 0x66], &info_body);

        let mut opus_head = Vec::with_capacity(19);
        opus_head.extend_from_slice(b"OpusHead");
        opus_head.push(1); // version
        opus_head.push(2); // stereo channels
        opus_head.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
        opus_head.extend_from_slice(&48_000u32.to_le_bytes()); // input sample rate
        opus_head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        opus_head.push(0); // channel mapping family

        let mut audio_body = Vec::new();
        audio_body.extend(ebml_element(&[0xB5], &48_000.0_f64.to_be_bytes())); // SamplingFrequency
        audio_body.extend(ebml_element(&[0x9F], &[2])); // Channels
        let audio = ebml_element(&[0xE1], &audio_body);

        let mut track_entry_body = Vec::new();
        track_entry_body.extend(ebml_element(&[0xD7], &[1])); // TrackNumber = 1
        track_entry_body.extend(ebml_element(&[0x73, 0xC5], &[1])); // TrackUID = 1
        track_entry_body.extend(ebml_element(&[0x83], &[2])); // TrackType = Audio
        track_entry_body.extend(ebml_element(&[0x86], b"A_OPUS")); // CodecID
        track_entry_body.extend(ebml_element(&[0x63, 0xA2], &opus_head)); // CodecPrivate
        track_entry_body.extend(audio);
        let track_entry = ebml_element(&[0xAE], &track_entry_body);
        let tracks = ebml_element(&[0x16, 0x54, 0xAE, 0x6B], &track_entry);

        let mut cluster_body = Vec::new();
        cluster_body.extend(ebml_element(&[0xE7], &[0])); // Cluster Timestamp = 0ms
        // Two 20ms stereo CELT silent Opus frames (track 1, relative ts 0ms & 20ms, keyframe 0x80)
        cluster_body.extend(ebml_element(
            &[0xA3],
            &[0x81, 0x00, 0x00, 0x80, 0xFC, 0xFF, 0xFE],
        ));
        cluster_body.extend(ebml_element(
            &[0xA3],
            &[0x81, 0x00, 0x14, 0x80, 0xFC, 0xFF, 0xFE],
        ));
        let cluster = ebml_element(&[0x1F, 0x43, 0xB6, 0x75], &cluster_body);

        let mut segment_body = Vec::new();
        segment_body.extend(info);
        segment_body.extend(tracks);
        segment_body.extend(cluster);
        let segment = ebml_element(&[0x18, 0x53, 0x80, 0x67], &segment_body);

        let mut file = Vec::with_capacity(ebml_header.len() + segment.len());
        file.extend(ebml_header);
        file.extend(segment);
        file
    }

    struct TempWebmFile {
        path: std::path::PathBuf,
    }

    impl TempWebmFile {
        fn write_minimal_opus(prefix: &str) -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(1);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("bragi-{prefix}-{}-{id}.webm", std::process::id()));
            std::fs::write(&path, build_minimal_webm_opus_bytes())
                .expect("failed to write minimal WebM Opus fixture");
            Self { path }
        }

        fn path(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for TempWebmFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    #[tokio::test]
    async fn webm_opus_reopen_recovers_after_eof_and_replays_from_zero() {
        let temp_file = TempWebmFile::write_minimal_opus("webm-eof-rewind-test");
        let temp_path = temp_file.path().to_path_buf();

        let http = reqwest::Client::new();
        let runtime = tokio::runtime::Handle::current();
        let codec_registry = build_codec_registry();
        let latest_generation = AtomicU64::new(7);
        let ctx = DecoderContext {
            http: &http,
            runtime: &runtime,
            codec_registry: &codec_registry,
            latest_generation: &latest_generation,
        };
        let pipe = SharedAudioPipe::new(48_000, 1.0);
        pipe.pcm.push_slice(&[0.1_f32, -0.1_f32]);
        pipe.samples_played.store(4096, Ordering::Relaxed);
        let stream = ResolvedAudioStream {
            url: String::new(),
            mime_type: "audio/webm; codecs=\"opus\"".into(),
            content_length: 0,
            duration_secs: 0.04,
            user_agent: None,
            loudness_db: None,
            info: crate::models::AudioStreamInfo {
                itag: 251,
                codec: "opus".into(),
                bitrate_kbps: 128,
                sample_rate: 48_000,
                quality_label: "Opus 128 kbps".into(),
                source: "cache".into(),
            },
        };

        let mut active = Some(
            open_active_decoder(
                &ctx,
                7,
                stream,
                Some(temp_path.clone()),
                0.0,
                false,
                OpenSeekPolicy::FallbackToStart,
            )
            .expect("open_active_decoder should open minimal WebM Opus file"),
        );

        // Drain every packet through the real MKV/EBML demuxer until EOF.
        let mut first_pass_packets = 0usize;
        {
            let dec = active.as_mut().unwrap();
            while let Ok(Some(packet)) = dec.format.next_packet() {
                if packet.track_id == dec.track_id {
                    let _ = dec
                        .decoder
                        .decode(&packet)
                        .expect("Opus frame should decode cleanly on first pass");
                    first_pass_packets += 1;
                }
            }
            dec.eof_reached = true;
            dec.ended_emitted = true;
        }
        assert_eq!(first_pass_packets, 2, "expected 2 Opus packets before EOF");

        // Verify that raw in-place MKV seek after EOF actually reproduces the EBML failure.
        let track_id = active.as_ref().unwrap().track_id;
        let direct_seek_res = active.as_mut().unwrap().format.seek(
            SeekMode::Coarse,
            SeekTo::Time {
                time: secs_to_time(0.0),
                track_id: Some(track_id),
            },
        );
        assert!(
            direct_seek_res.is_err(),
            "expected symphonia MKV demuxer in-place seek after EOF to error"
        );

        // Rewind to 0.0 after EOF — seek_or_reopen_active_decoder must transparently reopen
        // and reset state without failing.
        let rewound_outcome = seek_or_reopen_active_decoder(&ctx, &mut active, &pipe, 0.0)
            .expect("seek_or_reopen_active_decoder should cleanly recover from MKV EOF");
        assert_eq!(rewound_outcome, SeekOutcome::Seeked(0.0));
        assert!(pipe.pcm.is_empty());
        assert_eq!(pipe.samples_played.load(Ordering::Relaxed), 0);

        // Verify the reopened decoder starts cleanly from packet 0 and decodes both frames again.
        let mut replay_packets = 0usize;
        {
            let dec = active
                .as_mut()
                .expect("active decoder must remain installed");
            assert!(!dec.eof_reached);
            assert!(!dec.ended_emitted);
            assert!((dec.base_position_secs - 0.0).abs() < f64::EPSILON);
            while let Ok(Some(packet)) = dec.format.next_packet() {
                if packet.track_id == dec.track_id {
                    let _ = dec
                        .decoder
                        .decode(&packet)
                        .expect("Opus frame should decode cleanly on replay pass");
                    replay_packets += 1;
                }
            }
        }
        assert_eq!(replay_packets, 2, "expected 2 Opus packets on replay pass");
        assert!(
            temp_path.exists(),
            "reopen must never delete the cached file"
        );

        // Verify superseded generation is rejected cleanly without installing a stale decoder.
        latest_generation.store(8, Ordering::SeqCst);
        let stale_res = seek_or_reopen_active_decoder(&ctx, &mut active, &pipe, 0.0);
        assert!(stale_res.is_err());
        assert!(active.is_none());

        // Drop active decoder so Windows releases the file handle before RAII TempWebmFile cleanup.
        drop(active);
    }

    #[test]
    fn sponsor_skip_matcher_respects_bounds_and_ignored_uuids() {
        let segs = vec![
            SponsorSegment {
                uuid: "seg-1".into(),
                category: "sponsor".into(),
                start: 10.0,
                end: 25.0,
            },
            SponsorSegment {
                uuid: "seg-2".into(),
                category: "outro".into(),
                start: 40.0,
                end: 55.0,
            },
        ];
        let mut ignored = HashSet::new();

        assert!(find_pending_sponsor_skip(&segs, &ignored, 9.9).is_none());
        assert!(find_pending_sponsor_skip(&segs, &ignored, 24.7).is_none());

        let hit = find_pending_sponsor_skip(&segs, &ignored, 10.0).expect("segment start matches");
        assert_eq!(hit.uuid, "seg-1");
        assert_eq!(hit.to_secs, 25.0);

        let mid_hit =
            find_pending_sponsor_skip(&segs, &ignored, 20.0).expect("segment mid matches");
        ignored.insert(mid_hit.uuid);

        assert!(
            find_pending_sponsor_skip(&segs, &ignored, 20.0).is_none(),
            "suppressed segment UUID must not retry in a loop"
        );
        let next_hit = find_pending_sponsor_skip(&segs, &ignored, 45.0)
            .expect("distinct later segment must still match");
        assert_eq!(next_hit.uuid, "seg-2");
    }

    #[test]
    fn loudness_gain_attenuates_loud_tracks_bounds_boost_and_bypasses_when_disabled() {
        assert!((compute_loudness_gain(false, Some(6.0)) - 1.0).abs() < f64::EPSILON);
        assert!((compute_loudness_gain(true, None) - 1.0).abs() < f64::EPSILON);
        assert!((compute_loudness_gain(true, Some(f32::NAN)) - 1.0).abs() < f64::EPSILON);
        assert!((compute_loudness_gain(true, Some(f32::INFINITY)) - 1.0).abs() < f64::EPSILON);

        // +6 dB louder than target => attenuate by -6 dB (~0.501187)
        let atten = compute_loudness_gain(true, Some(6.0));
        assert!((atten - 10.0_f64.powf(-6.0 / 20.0)).abs() < 1e-6);

        // Extreme positive loudnessDb (+20 dB) => clamped at -12 dB attenuation
        let max_atten = compute_loudness_gain(true, Some(20.0));
        assert!((max_atten - 10.0_f64.powf(-12.0 / 20.0)).abs() < 1e-6);

        // Quiet track (-15 dB) => clamped at +4 dB boost
        let max_boost = compute_loudness_gain(true, Some(-15.0));
        assert!((max_boost - 10.0_f64.powf(4.0 / 20.0)).abs() < 1e-6);

        // Muted base gain (0.0) stays silent even when normalization boost is enabled
        assert_eq!(compute_effective_gain(0.0, true, Some(-15.0)), 0.0);
        // Unmuted base gain scales by bounded loudness gain
        let unmuted = compute_effective_gain(0.5, true, Some(6.0));
        assert!((unmuted - 0.5 * 10.0_f64.powf(-6.0 / 20.0)).abs() < 1e-6);
    }

    #[test]
    fn output_device_selection_matches_exact_case_insensitive_and_falls_back_to_default() {
        let devices = vec![
            "Speakers (Realtek)".to_string(),
            "Headphones (USB DAC)".to_string(),
            "headphones (usb dac)".to_string(),
        ];

        // None / empty / whitespace => None (system default)
        assert_eq!(select_output_device_index(None, &devices), None);
        assert_eq!(select_output_device_index(Some(""), &devices), None);
        assert_eq!(select_output_device_index(Some("   \t  "), &devices), None);

        // Exact match takes priority over earlier case-insensitive match
        assert_eq!(
            select_output_device_index(Some("headphones (usb dac)"), &devices),
            Some(2)
        );
        assert_eq!(
            select_output_device_index(Some("  Speakers (Realtek)  "), &devices),
            Some(0)
        );

        // Case-insensitive fallback when exact match misses
        assert_eq!(
            select_output_device_index(Some("HEADPHONES (USB DAC)"), &devices),
            Some(1)
        );

        // Untrimmed CPAL/driver descriptor names still match trimmed saved preferences
        let untrimmed_devices = vec![
            "Speakers (Realtek)".to_string(),
            "USB Audio DAC ".to_string(),
            "  Studio Monitor\t".to_string(),
        ];
        assert_eq!(
            select_output_device_index(Some("USB Audio DAC"), &untrimmed_devices),
            Some(1)
        );
        assert_eq!(
            select_output_device_index(Some("studio monitor"), &untrimmed_devices),
            Some(2)
        );

        // Unplugged / missing device => None (graceful fallback to default)
        assert_eq!(
            select_output_device_index(Some("Bluetooth Studio Monitors"), &devices),
            None
        );

        // Deduplication & sorting: default first, then case-insensitive alphabetical, trimmed
        let sorted = dedup_and_sort_output_devices([
            ("zeta DAC".to_string(), false),
            ("Alpha Speakers".to_string(), false),
            ("   ".to_string(), false),
            ("Main Headphones".to_string(), false),
            ("  Main Headphones  ".to_string(), true),
            ("beta Monitor".to_string(), false),
        ]);
        assert_eq!(
            sorted,
            vec![
                AudioOutputDevice {
                    name: "Main Headphones".to_string(),
                    is_default: true,
                },
                AudioOutputDevice {
                    name: "Alpha Speakers".to_string(),
                    is_default: false,
                },
                AudioOutputDevice {
                    name: "beta Monitor".to_string(),
                    is_default: false,
                },
                AudioOutputDevice {
                    name: "zeta DAC".to_string(),
                    is_default: false,
                },
            ]
        );
    }

    #[test]
    fn resample_pcm_queue_preserves_same_rate_and_rescales_rate_change() {
        // Same-rate switch leaves buffered stereo PCM untouched
        let original = vec![0.1_f32, -0.1, 0.25, -0.25, 0.5, -0.5];
        let same_rate = resample_pcm_vec_for_rate_change(original.clone(), 48_000, 48_000);
        assert_eq!(same_rate, original);

        // Empty buffer remains empty across rate change
        let empty = resample_pcm_vec_for_rate_change(Vec::new(), 48_000, 44_100);
        assert!(empty.is_empty());

        // 10ms stereo sine @ 48 kHz (480 frames) -> 44.1 kHz (~441 frames)
        let rate_change_in: Vec<f32> = (0..480)
            .flat_map(|i| {
                let s = (std::f64::consts::TAU * 1_000.0 * i as f64 / 48_000.0).sin() as f32;
                [s, -s]
            })
            .collect();
        let rate_change_out = resample_pcm_vec_for_rate_change(rate_change_in, 48_000, 44_100);
        assert_eq!(rate_change_out.len() % 2, 0);
        let out_frames = rate_change_out.len() / 2;
        assert!(
            (439..=443).contains(&out_frames),
            "expected ~441 resampled frames for 48kHz -> 44.1kHz, got {out_frames}"
        );
        assert!(rate_change_out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn open_with_default_fallback_retries_distinct_default_without_double_opening_same_device() {
        use std::cell::{Cell, RefCell};

        // 1. Preferred device opens cleanly -> Ok((val, false)), never invokes default_device_fn
        let default_calls = Cell::new(0usize);
        let opened = RefCell::new(Vec::new());
        let res = open_with_default_fallback(
            Some(("Headphones (USB DAC)".to_string(), "pref-dev")),
            || {
                default_calls.set(default_calls.get() + 1);
                Some(("Speakers (Realtek)".to_string(), "def-dev"))
            },
            |dev| {
                opened.borrow_mut().push(dev);
                Ok::<_, String>("stream-pref")
            },
        );
        let (val, used_fallback) = res.expect("preferred device should open cleanly");
        assert_eq!(val, "stream-pref");
        assert!(!used_fallback);
        assert_eq!(default_calls.get(), 0);
        assert_eq!(opened.borrow().as_slice(), ["pref-dev"]);

        // 2. Preferred device fails + distinct default succeeds -> Ok((val, true)), tries each once
        let default_calls = Cell::new(0usize);
        let opened = RefCell::new(Vec::new());
        let res = open_with_default_fallback(
            Some(("Headphones (BT)".to_string(), "pref-dev")),
            || {
                default_calls.set(default_calls.get() + 1);
                Some(("Speakers (Realtek)".to_string(), "def-dev"))
            },
            |dev| {
                opened.borrow_mut().push(dev);
                if dev == "pref-dev" {
                    Err("bt endpoint disconnected".to_string())
                } else {
                    Ok("stream-default")
                }
            },
        );
        let (val, used_fallback) = res.expect("distinct default fallback should succeed");
        assert_eq!(val, "stream-default");
        assert!(used_fallback);
        assert_eq!(default_calls.get(), 1);
        assert_eq!(opened.borrow().as_slice(), ["pref-dev", "def-dev"]);

        // 3. Preferred device fails + default has same name (case-insensitive / extra whitespace)
        //    -> returns preferred error directly without calling open_fn a second time
        let default_calls = Cell::new(0usize);
        let opened = RefCell::new(Vec::new());
        let res: Result<(&str, bool), String> = open_with_default_fallback(
            Some(("Speakers (Realtek)".to_string(), "pref-dev")),
            || {
                default_calls.set(default_calls.get() + 1);
                Some(("  speakers (realtek) \t".to_string(), "def-dev"))
            },
            |dev| {
                opened.borrow_mut().push(dev);
                Err("exclusive mode lock".to_string())
            },
        );
        assert_eq!(res, Err("exclusive mode lock".to_string()));
        assert_eq!(default_calls.get(), 1);
        assert_eq!(opened.borrow().as_slice(), ["pref-dev"]);

        // 4. Preferred device fails + distinct default also fails -> returns default device's error
        let default_calls = Cell::new(0usize);
        let opened = RefCell::new(Vec::new());
        let res: Result<(&str, bool), String> = open_with_default_fallback(
            Some(("Headphones (BT)".to_string(), "pref-dev")),
            || {
                default_calls.set(default_calls.get() + 1);
                Some(("Speakers (Realtek)".to_string(), "def-dev"))
            },
            |dev| {
                opened.borrow_mut().push(dev);
                if dev == "pref-dev" {
                    Err("pref open error".to_string())
                } else {
                    Err("default open error".to_string())
                }
            },
        );
        assert_eq!(res, Err("default open error".to_string()));
        assert_eq!(default_calls.get(), 1);
        assert_eq!(opened.borrow().as_slice(), ["pref-dev", "def-dev"]);

        // 5. Preferred is None + default succeeds -> Ok((val, false))
        let default_calls = Cell::new(0usize);
        let opened = RefCell::new(Vec::new());
        let res = open_with_default_fallback(
            None,
            || {
                default_calls.set(default_calls.get() + 1);
                Some(("Speakers (Realtek)".to_string(), "def-dev"))
            },
            |dev| {
                opened.borrow_mut().push(dev);
                Ok::<_, String>("stream-default")
            },
        );
        let (val, used_fallback) = res.expect("default device should open when preferred is None");
        assert_eq!(val, "stream-default");
        assert!(!used_fallback);
        assert_eq!(default_calls.get(), 1);
        assert_eq!(opened.borrow().as_slice(), ["def-dev"]);

        // 6. Both None -> Err("No audio output device found")
        let default_calls = Cell::new(0usize);
        let opened = RefCell::new(Vec::<&str>::new());
        let res: Result<(&str, bool), String> = open_with_default_fallback(
            None::<(String, &str)>,
            || {
                default_calls.set(default_calls.get() + 1);
                None
            },
            |dev| {
                opened.borrow_mut().push(dev);
                Ok("unreachable")
            },
        );
        assert_eq!(res, Err("No audio output device found".to_string()));
        assert_eq!(default_calls.get(), 1);
        assert!(opened.borrow().is_empty());
    }

    #[test]
    fn seek_target_at_track_end_helper_respects_margin_and_unknown_duration() {
        assert!(!is_seek_target_at_track_end(210.0, 213.0));
        assert!(!is_seek_target_at_track_end(212.49, 213.0));
        assert!(is_seek_target_at_track_end(212.5, 213.0));
        assert!(is_seek_target_at_track_end(213.0, 213.0));
        assert!(is_seek_target_at_track_end(220.0, 213.0));
        // Unknown or tiny duration must not prematurely classify seeks as end-of-track
        assert!(!is_seek_target_at_track_end(0.0, 0.0));
        assert!(!is_seek_target_at_track_end(10.0, 0.0));
        assert!(!is_seek_target_at_track_end(f64::NAN, 213.0));
    }

    #[tokio::test]
    async fn webm_opus_seek_past_end_returns_reached_end_instead_of_rewinding_to_zero() {
        let temp_file = TempWebmFile::write_minimal_opus("webm-seek-past-end-test");
        let temp_path = temp_file.path().to_path_buf();

        let http = reqwest::Client::new();
        let runtime = tokio::runtime::Handle::current();
        let codec_registry = build_codec_registry();
        let latest_generation = AtomicU64::new(11);
        let ctx = DecoderContext {
            http: &http,
            runtime: &runtime,
            codec_registry: &codec_registry,
            latest_generation: &latest_generation,
        };
        let pipe = SharedAudioPipe::new(48_000, 1.0);
        pipe.pcm.push_slice(&[0.1_f32, -0.1_f32]);
        pipe.is_playing.store(true, Ordering::Relaxed);
        pipe.samples_played.store(512, Ordering::Relaxed);
        let stream = ResolvedAudioStream {
            url: String::new(),
            mime_type: "audio/webm; codecs=\"opus\"".into(),
            content_length: 0,
            duration_secs: 213.0,
            user_agent: None,
            loudness_db: None,
            info: crate::models::AudioStreamInfo {
                itag: 251,
                codec: "opus".into(),
                bitrate_kbps: 128,
                sample_rate: 48_000,
                quality_label: "Opus 128 kbps".into(),
                source: "cache".into(),
            },
        };

        let mut active = Some(
            open_active_decoder(
                &ctx,
                11,
                stream,
                Some(temp_path.clone()),
                0.0,
                false,
                OpenSeekPolicy::FallbackToStart,
            )
            .expect("open_active_decoder should open minimal WebM Opus file"),
        );

        // 1. Pre-check path: seeking within END_OF_TRACK_SEEK_MARGIN_SECS of duration_secs
        let near_end = seek_or_reopen_active_decoder(&ctx, &mut active, &pipe, 212.8)
            .expect("near-end seek must resolve cleanly");
        assert_eq!(near_end, SeekOutcome::ReachedEnd);
        assert!(pipe.pcm.is_empty());

        // Reset EOF flag to exercise the in-place demuxer OutOfRange path when metadata duration
        // exceeds the actual last audio frame (40ms file vs 10.0s target).
        if let Some(dec) = active.as_mut() {
            dec.eof_reached = false;
        }
        let demuxer_oor = seek_or_reopen_active_decoder(&ctx, &mut active, &pipe, 10.0)
            .expect("in-place OutOfRange seek must return ReachedEnd, never rewind to 0.0");
        assert_eq!(demuxer_oor, SeekOutcome::ReachedEnd);

        // 2. Reopen path after EOF: drain all packets so MKV in-place seek errors on EOF, then
        //    seek past the end. Strict reopen must return ReachedEnd and NEVER silently rewind to 0.0.
        assert_eq!(
            seek_or_reopen_active_decoder(&ctx, &mut active, &pipe, 0.0)
                .expect("explicit rewind to 0.0 should still succeed"),
            SeekOutcome::Seeked(0.0)
        );
        {
            let dec = active.as_mut().unwrap();
            while let Ok(Some(_)) = dec.format.next_packet() {}
            dec.eof_reached = true;
        }
        let reopen_oor = seek_or_reopen_active_decoder(&ctx, &mut active, &pipe, 10.0)
            .expect("post-EOF reopen OutOfRange seek must return ReachedEnd, never rewind to 0.0");
        assert_eq!(reopen_oor, SeekOutcome::ReachedEnd);

        drop(active);
    }

    #[tokio::test]
    async fn webm_opus_sponsorblock_outro_skip_emits_track_ended_without_looping() {
        let temp_file = TempWebmFile::write_minimal_opus("webm-sb-outro-test");
        let temp_path = temp_file.path().to_path_buf();

        let latest_generation = Arc::new(AtomicU64::new(9));
        let (evt_tx, evt_rx) = mpsc::channel::<AudioEvent>();

        let engine = AudioEngineHandle::spawn_headless(
            AudioEngineInit {
                http: reqwest::Client::new(),
                runtime: tokio::runtime::Handle::current(),
                initial_eq: EqualizerConfig::default(),
                initial_volume: 80.0,
                initial_exp: true,
                initial_loudness_norm: false,
                initial_output_device: None,
                latest_generation: Arc::clone(&latest_generation),
            },
            move |evt| {
                let _ = evt_tx.send(evt);
            },
        );

        let stream = ResolvedAudioStream {
            url: String::new(),
            mime_type: "audio/webm; codecs=\"opus\"".into(),
            content_length: 0,
            duration_secs: 213.0,
            user_agent: None,
            loudness_db: None,
            info: crate::models::AudioStreamInfo {
                itag: 251,
                codec: "opus".into(),
                bitrate_kbps: 128,
                sample_rate: 48_000,
                quality_label: "Opus 128 kbps".into(),
                source: "cache".into(),
            },
        };

        // Stale-generation SponsorBlock segments (gen 8) must be ignored once gen 9 is active.
        engine.send(AudioCommand::SetSponsorSegments {
            generation: 8,
            segments: vec![SponsorSegment {
                uuid: "stale-seg".into(),
                category: "sponsor".into(),
                start: 0.0,
                end: 10.0,
            }],
        });
        // Current-generation outro segment spanning to the end of the track.
        engine.send(AudioCommand::SetSponsorSegments {
            generation: 9,
            segments: vec![SponsorSegment {
                uuid: "outro-seg".into(),
                category: "music_offtopic".into(),
                start: 0.0,
                end: 213.0,
            }],
        });
        engine.send(AudioCommand::Load {
            generation: 9,
            stream,
            local_path: Some(temp_path.clone()),
            start_secs: 0.0,
            auto_play: true,
        });

        let mut track_ended_count = 0usize;
        let mut sponsor_skipped_count = 0usize;
        let mut track_errors: Vec<String> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            match evt_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(AudioEvent::TrackEnded { generation: 9 }) => {
                    track_ended_count += 1;
                    break;
                }
                Ok(AudioEvent::SponsorSkipped(_)) => {
                    sponsor_skipped_count += 1;
                }
                Ok(AudioEvent::Error {
                    generation: 9,
                    message,
                    ..
                }) => {
                    track_errors.push(message);
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        drop(engine);

        assert_eq!(
            track_ended_count, 1,
            "end-of-track SponsorBlock skip must emit TrackEnded once instead of rewinding to 0:00"
        );
        assert_eq!(
            sponsor_skipped_count, 0,
            "end-of-track skip must not leave an Undo toast targeting the next track"
        );
        assert!(
            track_errors.is_empty(),
            "unexpected track errors during SponsorBlock outro skip: {track_errors:?}"
        );
    }

    #[tokio::test]
    async fn stale_set_sponsor_segments_is_ignored_by_audio_engine() {
        let temp_file = TempWebmFile::write_minimal_opus("webm-stale-sb-test");
        let temp_path = temp_file.path().to_path_buf();

        let latest_generation = Arc::new(AtomicU64::new(12));
        let (evt_tx, evt_rx) = mpsc::channel::<AudioEvent>();

        let engine = AudioEngineHandle::spawn_headless(
            AudioEngineInit {
                http: reqwest::Client::new(),
                runtime: tokio::runtime::Handle::current(),
                initial_eq: EqualizerConfig::default(),
                initial_volume: 80.0,
                initial_exp: true,
                initial_loudness_norm: false,
                initial_output_device: None,
                latest_generation: Arc::clone(&latest_generation),
            },
            move |evt| {
                let _ = evt_tx.send(evt);
            },
        );

        let stream = ResolvedAudioStream {
            url: String::new(),
            mime_type: "audio/webm; codecs=\"opus\"".into(),
            content_length: 0,
            duration_secs: 213.0,
            user_agent: None,
            loudness_db: None,
            info: crate::models::AudioStreamInfo {
                itag: 251,
                codec: "opus".into(),
                bitrate_kbps: 128,
                sample_rate: 48_000,
                quality_label: "Opus 128 kbps".into(),
                source: "cache".into(),
            },
        };

        // Load generation 12 with no segments, then send a late/stale SetSponsorSegments from gen 11.
        engine.send(AudioCommand::SetSponsorSegments {
            generation: 12,
            segments: Vec::new(),
        });
        engine.send(AudioCommand::Load {
            generation: 12,
            stream,
            local_path: Some(temp_path),
            start_secs: 0.0,
            auto_play: true,
        });
        engine.send(AudioCommand::SetSponsorSegments {
            generation: 11,
            segments: vec![SponsorSegment {
                uuid: "stale-outro".into(),
                category: "outro".into(),
                start: 0.0,
                end: 213.0,
            }],
        });

        // Wait deterministically for the initial ready Position event plus at least one post-command
        // decode/tick Position event (or an unexpected skip/end event) instead of sleeping a fixed duration.
        let mut position_ready_count = 0usize;
        let mut saw_stale_skip = false;
        let mut saw_unexpected_end = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match evt_rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                Ok(AudioEvent::Position {
                    generation: 12,
                    is_buffering: false,
                    ..
                }) => {
                    position_ready_count += 1;
                    if position_ready_count >= 2 {
                        break;
                    }
                }
                Ok(AudioEvent::SponsorSkipped(evt)) if evt.uuid == "stale-outro" => {
                    saw_stale_skip = true;
                    break;
                }
                Ok(AudioEvent::TrackEnded { generation: 12 }) => {
                    saw_unexpected_end = true;
                    break;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        drop(engine);

        assert!(
            position_ready_count >= 2,
            "expected generation 12 stream to emit load-ready and periodic Position events, got {position_ready_count}"
        );
        assert!(
            !saw_stale_skip && !saw_unexpected_end,
            "stale SetSponsorSegments from generation 11 must never trigger skips on generation 12"
        );
    }

    #[test]
    fn spsc_ring_enforces_full_empty_bounds_and_wrap_around() {
        let ring = SpscPcmRing::new(8);
        assert_eq!(ring.capacity(), 8);
        assert!(ring.is_empty());
        assert_eq!(ring.len(), 0);

        let (mut head, tail) = ring.sync_consumer();
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), None);

        // Push 10 samples into an 8-sample ring -> capped at 8
        let first_push: Vec<f32> = (0..10).map(|i| i as f32).collect();
        assert_eq!(ring.push_slice(&first_push), 8);
        assert_eq!(ring.len(), 8);
        assert_eq!(ring.push_slice(&[99.0, 100.0]), 0);

        // Pop 3 stereo frames (6 samples)
        let (mut head, tail) = ring.sync_consumer();
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((0.0, 1.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((2.0, 3.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((4.0, 5.0)));
        ring.commit_consumer_head(head);
        assert_eq!(ring.len(), 2);

        // Push 6 more samples -> wraps around end of backing buffer
        assert_eq!(
            ring.push_slice(&[10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0]),
            6
        );
        assert_eq!(ring.len(), 8);

        // Pop all 4 stereo frames -> exact FIFO order preserved across wrap-around
        let (mut head, tail) = ring.sync_consumer();
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((6.0, 7.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((10.0, 11.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((12.0, 13.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((14.0, 15.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), None);
        ring.commit_consumer_head(head);
        assert!(ring.is_empty());
    }

    #[test]
    fn spsc_ring_clear_and_drain_handle_detached_and_attached_consumers() {
        let ring = SpscPcmRing::new(8);

        // Advance cursor first so drain exercises wrap-around
        assert_eq!(ring.push_slice(&[1.0, 2.0, 3.0, 4.0]), 4);
        let (mut head, tail) = ring.sync_consumer();
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((1.0, 2.0)));
        ring.commit_consumer_head(head);

        assert_eq!(ring.push_slice(&[5.0, 6.0, 7.0, 8.0, 9.0, 10.0]), 6);
        let drained = ring.drain_to_vec();
        assert_eq!(drained, vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        assert!(ring.is_empty());

        // Detached clear restores full capacity
        assert_eq!(ring.push_slice(&[1.0; 8]), 8);
        ring.clear_detached();
        assert!(ring.is_empty());
        assert_eq!(ring.push_slice(&[2.0; 8]), 8);
        ring.clear_detached();

        // Attached consumer clear: len() immediately drops to 0, consumer skips pre-clear samples
        ring.set_consumer_attached(true);
        assert_eq!(ring.push_slice(&[10.0, 20.0, 30.0, 40.0]), 4);
        ring.clear_from_producer();
        assert_eq!(ring.len(), 0);
        assert_eq!(ring.push_slice(&[50.0, 60.0]), 2);
        assert_eq!(ring.len(), 2);

        let (mut head, tail) = ring.sync_consumer();
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), Some((50.0, 60.0)));
        assert_eq!(ring.pop_stereo_frame(&mut head, tail), None);
        ring.commit_consumer_head(head);
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn shared_audio_pipe_eq_handoff_is_non_blocking_when_pending_slot_is_locked() {
        let pipe = SharedAudioPipe::new(48_000, 1.0);
        let flat_no_limiter = EqualizerConfig {
            limiter_enabled: false,
            ..Default::default()
        };
        let mut eq = EqualizerDsp::new(48_000.0, &flat_no_limiter);
        assert!(eq.is_flat_settled());

        let boosted_cfg = EqualizerConfig {
            preamp_db: 6.0,
            limiter_enabled: false,
            ..Default::default()
        };
        pipe.request_eq_update(boosted_cfg);

        // Simulate producer holding pending_eq_cfg lock: callback must return false without blocking
        let held_guard = pipe.pending_eq_cfg.lock();
        assert!(!pipe.try_apply_pending_eq(&mut eq));
        assert!(eq.is_flat_settled());
        drop(held_guard);

        // Once unlocked, callback applies the pending EQ config cleanly
        assert!(pipe.try_apply_pending_eq(&mut eq));
        assert!(!eq.is_flat_settled());
        // Subsequent callback sees clean eq_dirty flag and skips work
        assert!(!pipe.try_apply_pending_eq(&mut eq));
    }
}
