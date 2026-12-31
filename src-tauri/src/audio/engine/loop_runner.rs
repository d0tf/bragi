use super::decoder::{
    ActiveDecoder, DecoderContext, OpenSeekPolicy, SeekOutcome, build_codec_registry,
    open_active_decoder, seek_or_reopen_active_decoder,
};
use super::device::{OutputRecoveryTracker, open_output_stream};
use super::resample::{convert_and_resample_to_stereo_into, resample_pcm_vec_for_rate_change};
use super::{
    AudioCommand, AudioEngineInit, AudioEvent, SharedAudioPipe, compute_effective_gain,
    is_generation_current,
};
use crate::models::{SponsorSegment, SponsorSkipEvent};
use crate::plugins::precise_volume::volume_percent_to_gain;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub(super) fn should_emit_track_ended(
    is_playing: bool,
    eof_reached: bool,
    ended_emitted: bool,
    queued_samples: usize,
) -> bool {
    is_playing && eof_reached && !ended_emitted && queued_samples < 64
}

#[inline]
pub(super) fn apply_play_without_rewind(active: &Option<ActiveDecoder>, pipe: &SharedAudioPipe) {
    if active.is_some() {
        pipe.is_playing.store(true, Ordering::Relaxed);
    } else {
        pipe.is_playing.store(false, Ordering::Relaxed);
    }
}

pub(super) const MAX_CONSECUTIVE_IO_ERRORS: u32 = 3;
pub(super) const MAX_CONSECUTIVE_DECODE_ERRORS: u32 = 16;

pub(super) fn should_abort_on_error(is_io_error: bool, consecutive_errors: u32) -> bool {
    let limit = if is_io_error {
        MAX_CONSECUTIVE_IO_ERRORS
    } else {
        MAX_CONSECUTIVE_DECODE_ERRORS
    };
    consecutive_errors >= limit
}

#[inline]
pub(super) fn should_abort_on_io_error(kind: std::io::ErrorKind, consecutive_errors: u32) -> bool {
    kind == std::io::ErrorKind::PermissionDenied || should_abort_on_error(true, consecutive_errors)
}

#[inline]
fn current_decoder_position_secs(dec: &ActiveDecoder, pipe: &SharedAudioPipe) -> f64 {
    let played_frames = pipe.samples_played.load(Ordering::Relaxed);
    let output_rate = pipe.output_sample_rate.load(Ordering::Relaxed).max(1) as f64;
    let pos = dec.base_position_secs + (played_frames as f64 / output_rate);
    if pos.is_finite() { pos.max(0.0) } else { 0.0 }
}

pub(super) const MAX_PCM_BUFFER_SAMPLES: usize = 48_000 * 2 * 6; // ~6 seconds stereo ring baseline
const MAX_DECODE_PACKETS_PER_ITER: usize = 24; // ~480 ms Opus burst per loop tick (<2 ms CPU)

/// Target ~4 seconds of decoded stereo PCM at the active output sample rate,
/// safely capped at 75% of the power-of-two ring capacity (handles 44.1–192 kHz WASAPI endpoints).
pub(super) fn pcm_refill_target_samples(output_sample_rate: u32, ring_capacity: usize) -> usize {
    let rate = output_sample_rate.max(8_000) as usize;
    let desired = rate.saturating_mul(2).saturating_mul(4);
    let max_safe = (ring_capacity / 4).saturating_mul(3);
    desired.min(max_safe).max(2)
}

pub(super) const MAX_IGNORED_SPONSOR_UUIDS: usize = 64;

pub(super) fn record_ignored_sponsor_uuid(ignored_uuids: &mut HashSet<String>, uuid: String) {
    if ignored_uuids.len() < MAX_IGNORED_SPONSOR_UUIDS {
        ignored_uuids.insert(uuid);
    }
}

pub(super) fn find_pending_sponsor_skip(
    segments: &[SponsorSegment],
    ignored_uuids: &HashSet<String>,
    pos_secs: f64,
) -> Option<SponsorSkipEvent> {
    segments
        .iter()
        .find(|s| {
            !ignored_uuids.contains(&s.uuid) && pos_secs >= s.start && pos_secs < (s.end - 0.35)
        })
        .map(|seg| SponsorSkipEvent {
            category: seg.category.clone(),
            from_secs: pos_secs,
            to_secs: seg.end,
            uuid: seg.uuid.clone(),
        })
}

pub(super) fn run_audio_thread(
    init: AudioEngineInit,
    headless: bool,
    cmd_rx: mpsc::Receiver<AudioCommand>,
    event_cb: impl Fn(AudioEvent) + Send + 'static,
) {
    let AudioEngineInit {
        http,
        runtime,
        initial_eq: mut eq_cfg,
        initial_volume,
        initial_exp,
        initial_loudness_norm: mut loudness_norm_enabled,
        initial_output_device: mut preferred_output_device,
        latest_generation,
    } = init;
    let mut base_volume_gain: f64 = volume_percent_to_gain(initial_volume, initial_exp) as f64;
    let mut active_loudness_db: Option<f32> = None;
    let default_sample_rate = 48_000u32;
    let initial_gain =
        compute_effective_gain(base_volume_gain, loudness_norm_enabled, active_loudness_db);
    let pipe = Arc::new(SharedAudioPipe::new(default_sample_rate, initial_gain));

    let stream_error_flag = Arc::new(AtomicBool::new(false));
    let mut recovery = OutputRecoveryTracker::new();
    let mut output_stream: Option<cpal::Stream> = if headless {
        None
    } else {
        match open_output_stream(
            &pipe,
            &stream_error_flag,
            preferred_output_device.as_deref(),
            &eq_cfg,
        ) {
            Ok((stream, rate)) => {
                pipe.output_sample_rate.store(rate, Ordering::Relaxed);
                Some(stream)
            }
            Err(err) => {
                tracing::warn!("Initial audio output stream unavailable: {err}");
                event_cb(AudioEvent::Error {
                    generation: 0,
                    message: err,
                    recoverable_position_secs: None,
                });
                None
            }
        }
    };

    let codec_registry = build_codec_registry();
    let decoder_ctx = DecoderContext {
        http: &http,
        runtime: &runtime,
        codec_registry: &codec_registry,
        latest_generation: &latest_generation,
    };

    let mut active: Option<ActiveDecoder> = None;
    let mut sponsor_segments: Vec<SponsorSegment> = Vec::new();
    let mut ignored_sponsor_uuids: HashSet<String> = HashSet::new();
    let mut last_tick = std::time::Instant::now();
    let mut scratch_interleaved: Vec<f32> = Vec::with_capacity(8192);
    let mut scratch_stereo: Vec<f32> = Vec::with_capacity(8192);
    let mut pending_cmd: Option<AudioCommand> = None;

    loop {
        // 0. Drop any active decoder whose playback generation has already been superseded
        if active
            .as_ref()
            .is_some_and(|dec| !is_generation_current(&latest_generation, dec.generation))
        {
            pipe.clear_playback_state();
            sponsor_segments.clear();
            ignored_sponsor_uuids.clear();
            active = None;
        }

        // 1. Drain pending commands
        loop {
            let cmd = if let Some(cmd) = pending_cmd.take() {
                cmd
            } else {
                match cmd_rx.try_recv() {
                    Ok(cmd) => cmd,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            };
            match cmd {
                AudioCommand::Load {
                    generation,
                    stream,
                    local_path,
                    start_secs,
                    auto_play,
                } => {
                    if !is_generation_current(&latest_generation, generation) {
                        continue;
                    }

                    recovery.reset();
                    pipe.clear_playback_state();
                    ignored_sponsor_uuids.clear();
                    active = None;

                    event_cb(AudioEvent::Position {
                        generation,
                        position_secs: start_secs,
                        duration_secs: stream.duration_secs.max(0.0),
                        is_playing: auto_play,
                        is_buffering: true,
                    });

                    match open_active_decoder(
                        &decoder_ctx,
                        generation,
                        stream,
                        local_path,
                        start_secs,
                        true,
                        OpenSeekPolicy::FallbackToStart,
                    ) {
                        Ok(dec) => {
                            if !is_generation_current(&latest_generation, generation) {
                                drop(dec);
                                pipe.clear_playback_state();
                                continue;
                            }
                            active_loudness_db = dec.stream.loudness_db;
                            pipe.set_target_gain(compute_effective_gain(
                                base_volume_gain,
                                loudness_norm_enabled,
                                active_loudness_db,
                            ));
                            let actual_start = dec.base_position_secs;
                            let duration_secs = dec.duration_secs;
                            active = Some(dec);
                            pipe.is_playing.store(auto_play, Ordering::Relaxed);
                            event_cb(AudioEvent::Position {
                                generation,
                                position_secs: actual_start,
                                duration_secs,
                                is_playing: auto_play,
                                is_buffering: false,
                            });
                        }
                        Err(err) => {
                            if is_generation_current(&latest_generation, generation) {
                                event_cb(AudioEvent::Error {
                                    generation,
                                    message: err.into_message(),
                                    recoverable_position_secs: None,
                                });
                            } else {
                                pipe.clear_playback_state();
                            }
                        }
                    }
                }
                AudioCommand::Play => {
                    recovery.reset();
                    if active.as_ref().is_some_and(|dec| {
                        !is_generation_current(&latest_generation, dec.generation)
                    }) {
                        pipe.clear_playback_state();
                        sponsor_segments.clear();
                        ignored_sponsor_uuids.clear();
                        active = None;
                        continue;
                    }
                    let needs_rewind = active.as_ref().is_some_and(|dec| {
                        dec.ended_emitted || (dec.eof_reached && pipe.pcm.is_empty())
                    });
                    if needs_rewind {
                        if let Some(generation) = active.as_ref().map(|dec| dec.generation) {
                            match seek_or_reopen_active_decoder(
                                &decoder_ctx,
                                &mut active,
                                &pipe,
                                0.0,
                            ) {
                                Ok(SeekOutcome::Seeked(actual_pos)) => {
                                    ignored_sponsor_uuids.clear();
                                    if is_generation_current(&latest_generation, generation) {
                                        pipe.is_playing.store(true, Ordering::Relaxed);
                                        if let Some(dec) = active.as_ref() {
                                            event_cb(AudioEvent::Position {
                                                generation: dec.generation,
                                                position_secs: actual_pos,
                                                duration_secs: dec.duration_secs,
                                                is_playing: true,
                                                is_buffering: false,
                                            });
                                        }
                                    } else {
                                        pipe.clear_playback_state();
                                        sponsor_segments.clear();
                                        active = None;
                                    }
                                }
                                Ok(SeekOutcome::ReachedEnd) => {
                                    pipe.is_playing.store(false, Ordering::Relaxed);
                                }
                                Err(e) => {
                                    pipe.is_playing.store(false, Ordering::Relaxed);
                                    if is_generation_current(&latest_generation, generation) {
                                        event_cb(AudioEvent::Error {
                                            generation,
                                            message: format!(
                                                "Failed to rewind track for replay: {e}"
                                            ),
                                            recoverable_position_secs: None,
                                        });
                                    } else {
                                        pipe.clear_playback_state();
                                        sponsor_segments.clear();
                                        ignored_sponsor_uuids.clear();
                                    }
                                }
                            }
                        }
                    } else {
                        apply_play_without_rewind(&active, &pipe);
                    }
                }
                AudioCommand::Pause => {
                    pipe.is_playing.store(false, Ordering::Relaxed);
                }
                AudioCommand::Stop => {
                    pipe.clear_playback_state();
                    sponsor_segments.clear();
                    ignored_sponsor_uuids.clear();
                    active = None;
                    active_loudness_db = None;
                    pipe.set_target_gain(compute_effective_gain(
                        base_volume_gain,
                        loudness_norm_enabled,
                        active_loudness_db,
                    ));
                }
                AudioCommand::Seek(secs) => {
                    if active.as_ref().is_some_and(|dec| {
                        !is_generation_current(&latest_generation, dec.generation)
                    }) {
                        pipe.clear_playback_state();
                        sponsor_segments.clear();
                        ignored_sponsor_uuids.clear();
                        active = None;
                        continue;
                    }
                    if let Some((generation, was_ended, is_network_stream)) = active
                        .as_ref()
                        .map(|dec| (dec.generation, dec.ended_emitted, dec.local_path.is_none()))
                    {
                        match seek_or_reopen_active_decoder(&decoder_ctx, &mut active, &pipe, secs)
                        {
                            Ok(SeekOutcome::Seeked(actual_pos)) => {
                                if was_ended && actual_pos < 0.25 {
                                    ignored_sponsor_uuids.clear();
                                }
                                if let Some(dec) = active.as_ref()
                                    && is_generation_current(&latest_generation, dec.generation)
                                {
                                    event_cb(AudioEvent::Position {
                                        generation: dec.generation,
                                        position_secs: actual_pos,
                                        duration_secs: dec.duration_secs,
                                        is_playing: pipe.is_playing.load(Ordering::Relaxed),
                                        is_buffering: false,
                                    });
                                }
                            }
                            Ok(SeekOutcome::ReachedEnd) => {
                                if is_generation_current(&latest_generation, generation) {
                                    if pipe.is_playing.load(Ordering::Relaxed) {
                                        if let Some(dec) = active.as_mut() {
                                            dec.eof_reached = true;
                                            dec.ended_emitted = true;
                                        }
                                        pipe.is_playing.store(false, Ordering::Relaxed);
                                        pipe.pcm.clear_from_producer();
                                        event_cb(AudioEvent::TrackEnded { generation });
                                    } else if let Some(dec) = active.as_ref() {
                                        event_cb(AudioEvent::Position {
                                            generation: dec.generation,
                                            position_secs: dec.duration_secs,
                                            duration_secs: dec.duration_secs,
                                            is_playing: false,
                                            is_buffering: false,
                                        });
                                    }
                                }
                            }
                            Err(e) => {
                                pipe.clear_playback_state();
                                active = None;
                                if is_generation_current(&latest_generation, generation) {
                                    tracing::warn!("Seek to {secs:.2}s failed: {e}");
                                    event_cb(AudioEvent::Error {
                                        generation,
                                        message: format!("Failed to seek audio stream: {e}"),
                                        recoverable_position_secs: is_network_stream.then_some(
                                            if secs.is_finite() { secs.max(0.0) } else { 0.0 },
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
                AudioCommand::SetVolume {
                    volume_percent,
                    exponential,
                    muted,
                } => {
                    base_volume_gain = if muted {
                        0.0
                    } else {
                        volume_percent_to_gain(volume_percent, exponential) as f64
                    };
                    pipe.set_target_gain(compute_effective_gain(
                        base_volume_gain,
                        loudness_norm_enabled,
                        active_loudness_db,
                    ));
                }
                AudioCommand::SetLoudnessNormalization(enabled) => {
                    loudness_norm_enabled = enabled;
                    pipe.set_target_gain(compute_effective_gain(
                        base_volume_gain,
                        loudness_norm_enabled,
                        active_loudness_db,
                    ));
                }
                AudioCommand::SetOutputDevice(next_device) => {
                    preferred_output_device = next_device;
                    if headless {
                        continue;
                    }
                    // Drop the active CPAL stream first so Windows WASAPI releases the previous
                    // endpoint handle cleanly and no audio callback can advance `samples_played`
                    // or pop from the ring buffer while we snapshot position and update the pipe.
                    drop(output_stream.take());
                    pipe.pcm.set_consumer_attached(false);

                    let prev_rate = pipe.output_sample_rate.load(Ordering::Relaxed).max(1);
                    let played = pipe.samples_played.swap(0, Ordering::Relaxed);
                    let pending_pcm = if let Some(dec) = active.as_mut() {
                        dec.base_position_secs += played as f64 / (prev_rate as f64);
                        pipe.pcm.drain_to_vec()
                    } else {
                        pipe.pcm.clear_detached();
                        pipe.eq_reset_pending.store(true, Ordering::Release);
                        Vec::new()
                    };

                    recovery.reset();
                    stream_error_flag.store(false, Ordering::Release);
                    let was_playing = pipe.is_playing.swap(false, Ordering::SeqCst);

                    match open_output_stream(
                        &pipe,
                        &stream_error_flag,
                        preferred_output_device.as_deref(),
                        &eq_cfg,
                    ) {
                        Ok((new_stream, new_rate)) => {
                            pipe.output_sample_rate.store(new_rate, Ordering::Relaxed);
                            if !pending_pcm.is_empty() && active.is_some() {
                                let converted = resample_pcm_vec_for_rate_change(
                                    pending_pcm,
                                    prev_rate,
                                    new_rate,
                                );
                                pipe.pcm.push_slice(&converted);
                            }
                            pipe.is_playing.store(was_playing, Ordering::SeqCst);
                            output_stream = Some(new_stream);
                            tracing::info!(
                                "Switched audio output device to {:?} ({new_rate} Hz)",
                                preferred_output_device
                            );
                        }
                        Err(e) => {
                            if !pending_pcm.is_empty() && active.is_some() {
                                pipe.pcm.push_slice(&pending_pcm);
                            }
                            pipe.is_playing.store(was_playing, Ordering::SeqCst);
                            let _ = recovery.record_failure(Instant::now());
                            tracing::warn!(
                                "Failed to switch audio output device to {:?}: {e}",
                                preferred_output_device
                            );
                        }
                    }
                }
                AudioCommand::UpdateEq(new_cfg) => {
                    eq_cfg = new_cfg.clone();
                    pipe.request_eq_update(new_cfg);
                }
                AudioCommand::SetSponsorSegments {
                    generation,
                    segments,
                } => {
                    if is_generation_current(&latest_generation, generation) {
                        sponsor_segments = segments;
                    }
                }
                AudioCommand::UndoSponsorSkip { uuid, seek_to_secs } => {
                    record_ignored_sponsor_uuid(&mut ignored_sponsor_uuids, uuid);
                    if active.as_ref().is_some_and(|dec| {
                        !is_generation_current(&latest_generation, dec.generation)
                    }) {
                        pipe.clear_playback_state();
                        sponsor_segments.clear();
                        ignored_sponsor_uuids.clear();
                        active = None;
                        continue;
                    }
                    if let Some(generation) = active.as_ref().map(|dec| dec.generation) {
                        match seek_or_reopen_active_decoder(
                            &decoder_ctx,
                            &mut active,
                            &pipe,
                            seek_to_secs,
                        ) {
                            Ok(SeekOutcome::Seeked(actual_pos)) => {
                                if let Some(dec) = active.as_ref()
                                    && is_generation_current(&latest_generation, dec.generation)
                                {
                                    event_cb(AudioEvent::Position {
                                        generation: dec.generation,
                                        position_secs: actual_pos,
                                        duration_secs: dec.duration_secs,
                                        is_playing: pipe.is_playing.load(Ordering::Relaxed),
                                        is_buffering: false,
                                    });
                                }
                            }
                            Ok(SeekOutcome::ReachedEnd) => {
                                if is_generation_current(&latest_generation, generation) {
                                    if let Some(dec) = active.as_mut() {
                                        dec.eof_reached = true;
                                        dec.ended_emitted = true;
                                    }
                                    pipe.is_playing.store(false, Ordering::Relaxed);
                                    pipe.pcm.clear_from_producer();
                                    event_cb(AudioEvent::TrackEnded { generation });
                                }
                            }
                            Err(e) => {
                                pipe.clear_playback_state();
                                if is_generation_current(&latest_generation, generation) {
                                    tracing::warn!(
                                        "UndoSponsorSkip seek to {seek_to_secs:.2}s failed: {e}"
                                    );
                                    event_cb(AudioEvent::Error {
                                        generation,
                                        message: format!("Failed to undo SponsorBlock skip: {e}"),
                                        recoverable_position_secs: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Re-check stale generation after draining commands
        if active
            .as_ref()
            .is_some_and(|dec| !is_generation_current(&latest_generation, dec.generation))
        {
            pipe.clear_playback_state();
            sponsor_segments.clear();
            ignored_sponsor_uuids.clear();
            active = None;
        }

        // 1b. Handle CPAL output stream errors and recover the default device if needed
        let now = Instant::now();
        let had_stream_error = stream_error_flag.swap(false, Ordering::AcqRel);
        if had_stream_error {
            drop(output_stream.take());
            pipe.pcm.set_consumer_attached(false);
            let prev_rate = pipe.output_sample_rate.load(Ordering::Relaxed).max(1);
            let played = pipe.samples_played.swap(0, Ordering::Relaxed);
            if let Some(dec) = active.as_mut() {
                dec.base_position_secs += played as f64 / (prev_rate as f64);
            } else {
                pipe.pcm.clear_detached();
                pipe.eq_reset_pending.store(true, Ordering::Release);
            }
        }

        if !headless
            && output_stream.is_none()
            && (had_stream_error || (active.is_some() && pipe.is_playing.load(Ordering::Relaxed)))
            && recovery.can_attempt_at(now)
        {
            let prev_rate = pipe.output_sample_rate.load(Ordering::Relaxed).max(1);
            let pending_pcm = if active.is_some() {
                pipe.pcm.drain_to_vec()
            } else {
                pipe.pcm.clear_detached();
                Vec::new()
            };
            let was_playing = pipe.is_playing.swap(false, Ordering::SeqCst);
            match open_output_stream(
                &pipe,
                &stream_error_flag,
                preferred_output_device.as_deref(),
                &eq_cfg,
            ) {
                Ok((new_stream, new_rate)) => {
                    pipe.output_sample_rate.store(new_rate, Ordering::Relaxed);
                    if !pending_pcm.is_empty() && active.is_some() {
                        let converted =
                            resample_pcm_vec_for_rate_change(pending_pcm, prev_rate, new_rate);
                        pipe.pcm.push_slice(&converted);
                    }
                    pipe.is_playing.store(was_playing, Ordering::SeqCst);
                    output_stream = Some(new_stream);
                    recovery.record_success();
                    tracing::info!("Audio output stream recovered at {new_rate} Hz");
                }
                Err(err) => {
                    if !pending_pcm.is_empty() && active.is_some() {
                        pipe.pcm.push_slice(&pending_pcm);
                    }
                    pipe.is_playing.store(was_playing, Ordering::SeqCst);
                    tracing::warn!("Audio output recovery attempt failed: {err}");
                    if recovery.record_failure(now) {
                        pipe.is_playing.store(false, Ordering::Relaxed);
                        let err_generation = active.as_ref().map(|d| d.generation).unwrap_or(0);
                        if err_generation == 0
                            || is_generation_current(&latest_generation, err_generation)
                        {
                            event_cb(AudioEvent::Error {
                                generation: err_generation,
                                message: format!("Audio output device unavailable: {err}"),
                                recoverable_position_secs: None,
                            });
                        }
                    }
                }
            }
        }

        // 2. Decode packets ahead in responsive bursts to keep the CPAL PCM ring comfortably fed
        let mut abort_error: Option<(u64, String, Option<f64>)> = None;
        let mut stale_active = false;
        let mut pending_sponsor_skip: Option<SponsorSkipEvent> = None;
        let mut hit_decode_or_io_error = false;
        let ring_capacity = pipe.pcm.capacity();
        if let Some(dec) = active.as_mut() {
            if !is_generation_current(&latest_generation, dec.generation) {
                stale_active = true;
            } else if !dec.ended_emitted {
                let out_rate_for_target = pipe.output_sample_rate.load(Ordering::Relaxed).max(1);
                let refill_target = pcm_refill_target_samples(out_rate_for_target, ring_capacity);
                for pkt_idx in 0..MAX_DECODE_PACKETS_PER_ITER {
                    if dec.eof_reached
                        || pipe.pcm.len() >= refill_target
                        || stale_active
                        || abort_error.is_some()
                    {
                        break;
                    }
                    if pkt_idx > 0 {
                        if !is_generation_current(&latest_generation, dec.generation) {
                            stale_active = true;
                            break;
                        }
                        if pending_cmd.is_none() {
                            match cmd_rx.try_recv() {
                                Ok(cmd) => {
                                    pending_cmd = Some(cmd);
                                    break;
                                }
                                Err(mpsc::TryRecvError::Empty) => {}
                                Err(mpsc::TryRecvError::Disconnected) => return,
                            }
                        }
                    }

                    match dec.format.next_packet() {
                        Ok(Some(packet)) => {
                            if !is_generation_current(&latest_generation, dec.generation) {
                                stale_active = true;
                                break;
                            } else if packet.track_id == dec.track_id {
                                match dec.decoder.decode(&packet) {
                                    Ok(audio_buf) => {
                                        dec.consecutive_errors = 0;
                                        if !is_generation_current(
                                            &latest_generation,
                                            dec.generation,
                                        ) {
                                            stale_active = true;
                                            break;
                                        } else {
                                            scratch_interleaved.clear();
                                            audio_buf
                                                .copy_to_vec_interleaved(&mut scratch_interleaved);
                                            if !scratch_interleaved.is_empty() {
                                                let out_rate = pipe
                                                    .output_sample_rate
                                                    .load(Ordering::Relaxed)
                                                    .max(1);
                                                if is_generation_current(
                                                    &latest_generation,
                                                    dec.generation,
                                                ) {
                                                    if dec.src_channels == 2
                                                        && dec.src_rate == out_rate
                                                    {
                                                        pipe.pcm.push_slice(&scratch_interleaved);
                                                    } else {
                                                        convert_and_resample_to_stereo_into(
                                                            &scratch_interleaved,
                                                            dec.src_channels,
                                                            dec.src_rate,
                                                            out_rate,
                                                            &mut scratch_stereo,
                                                        );
                                                        pipe.pcm.push_slice(&scratch_stereo);
                                                    }
                                                } else {
                                                    stale_active = true;
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        hit_decode_or_io_error = true;
                                        dec.consecutive_errors += 1;
                                        if should_abort_on_error(false, dec.consecutive_errors) {
                                            abort_error = Some((
                                                dec.generation,
                                                format!("Audio decode failed: {e}"),
                                                None,
                                            ));
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        Ok(None) => {
                            dec.eof_reached = true;
                            break;
                        }
                        Err(symphonia::core::errors::Error::IoError(ref e))
                            if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                        {
                            dec.eof_reached = true;
                            break;
                        }
                        Err(symphonia::core::errors::Error::IoError(ref e)) => {
                            hit_decode_or_io_error = true;
                            dec.consecutive_errors += 1;
                            if should_abort_on_io_error(e.kind(), dec.consecutive_errors) {
                                let recoverable_pos = dec
                                    .local_path
                                    .is_none()
                                    .then(|| current_decoder_position_secs(dec, &pipe));
                                abort_error = Some((
                                    dec.generation,
                                    format!("Audio stream interrupted: {e}"),
                                    recoverable_pos,
                                ));
                            }
                            break;
                        }
                        Err(e) => {
                            hit_decode_or_io_error = true;
                            dec.consecutive_errors += 1;
                            if should_abort_on_error(false, dec.consecutive_errors) {
                                abort_error = Some((
                                    dec.generation,
                                    format!("Audio decode failed: {e}"),
                                    None,
                                ));
                            }
                            break;
                        }
                    }
                }

                if !stale_active && abort_error.is_none() {
                    if !is_generation_current(&latest_generation, dec.generation) {
                        stale_active = true;
                    } else {
                        // Compute live playback position
                        let played_frames = pipe.samples_played.load(Ordering::Relaxed);
                        let output_rate =
                            pipe.output_sample_rate.load(Ordering::Relaxed).max(1) as f64;
                        let pos_secs =
                            dec.base_position_secs + (played_frames as f64 / output_rate);

                        // SponsorBlock frame-accurate auto-skip check
                        if pipe.is_playing.load(Ordering::Relaxed) && !sponsor_segments.is_empty() {
                            pending_sponsor_skip = find_pending_sponsor_skip(
                                &sponsor_segments,
                                &ignored_sponsor_uuids,
                                pos_secs,
                            );
                        }

                        // Check end-of-track
                        if !stale_active
                            && pending_sponsor_skip.is_none()
                            && should_emit_track_ended(
                                pipe.is_playing.load(Ordering::Relaxed),
                                dec.eof_reached,
                                dec.ended_emitted,
                                pipe.pcm.len(),
                            )
                        {
                            dec.ended_emitted = true;
                            pipe.is_playing.store(false, Ordering::Relaxed);
                            if is_generation_current(&latest_generation, dec.generation) {
                                event_cb(AudioEvent::TrackEnded {
                                    generation: dec.generation,
                                });
                            } else {
                                stale_active = true;
                            }
                            if !stale_active {
                                continue;
                            }
                        }

                        // Emit smooth ~12Hz UI position ticks (needed for Apple Music karaoke sweep!)
                        if !stale_active
                            && pending_sponsor_skip.is_none()
                            && last_tick.elapsed() >= Duration::from_millis(80)
                        {
                            last_tick = std::time::Instant::now();
                            if is_generation_current(&latest_generation, dec.generation) {
                                event_cb(AudioEvent::Position {
                                    generation: dec.generation,
                                    position_secs: pos_secs,
                                    duration_secs: dec.duration_secs,
                                    is_playing: pipe.is_playing.load(Ordering::Relaxed),
                                    is_buffering: false,
                                });
                            } else {
                                stale_active = true;
                            }
                        }
                    }
                }
            }
        }

        if !stale_active
            && abort_error.is_none()
            && let Some(evt) = pending_sponsor_skip
            && let Some(generation) = active.as_ref().map(|d| d.generation)
        {
            match seek_or_reopen_active_decoder(&decoder_ctx, &mut active, &pipe, evt.to_secs) {
                Ok(SeekOutcome::Seeked(actual_pos)) => {
                    if is_generation_current(&latest_generation, generation) {
                        // Record every completed auto-skip for this playthrough so a
                        // segment can never re-trigger in a loop (e.g. keyframe snap).
                        record_ignored_sponsor_uuid(&mut ignored_sponsor_uuids, evt.uuid.clone());
                        if let Some(dec) = active.as_ref() {
                            event_cb(AudioEvent::Position {
                                generation: dec.generation,
                                position_secs: actual_pos,
                                duration_secs: dec.duration_secs,
                                is_playing: pipe.is_playing.load(Ordering::Relaxed),
                                is_buffering: false,
                            });
                        }
                        event_cb(AudioEvent::SponsorSkipped(evt));
                    } else {
                        stale_active = true;
                    }
                }
                Ok(SeekOutcome::ReachedEnd) => {
                    if is_generation_current(&latest_generation, generation) {
                        record_ignored_sponsor_uuid(&mut ignored_sponsor_uuids, evt.uuid.clone());
                        if let Some(dec) = active.as_mut() {
                            dec.eof_reached = true;
                            dec.ended_emitted = true;
                        }
                        pipe.is_playing.store(false, Ordering::Relaxed);
                        pipe.pcm.clear_from_producer();
                        event_cb(AudioEvent::TrackEnded { generation });
                    } else {
                        stale_active = true;
                    }
                }
                Err(e) => {
                    if is_generation_current(&latest_generation, generation) {
                        record_ignored_sponsor_uuid(&mut ignored_sponsor_uuids, evt.uuid);
                        tracing::warn!(
                            "SponsorBlock auto-skip to {:.2}s failed; suppressing retries for segment: {e}",
                            evt.to_secs
                        );
                    } else {
                        stale_active = true;
                    }
                }
            }
        }

        if stale_active {
            pipe.clear_playback_state();
            sponsor_segments.clear();
            ignored_sponsor_uuids.clear();
            active = None;
            continue;
        }

        if let Some((err_generation, msg, recoverable_position_secs)) = abort_error {
            pipe.clear_playback_state();
            active = None;
            if is_generation_current(&latest_generation, err_generation) {
                event_cb(AudioEvent::Error {
                    generation: err_generation,
                    message: msg,
                    recoverable_position_secs,
                });
            }
            continue;
        }

        if pending_cmd.is_some() {
            continue;
        }

        let refill_target = pcm_refill_target_samples(
            pipe.output_sample_rate.load(Ordering::Relaxed).max(1),
            ring_capacity,
        );
        let needs_refill = active.is_some()
            && !active
                .as_ref()
                .is_some_and(|d| d.ended_emitted || d.eof_reached)
            && pipe.pcm.len() < refill_target;
        let needs_active_loop = (active.is_some()
            && !active.as_ref().is_some_and(|d| d.ended_emitted)
            && (pipe.is_playing.load(Ordering::Relaxed) || needs_refill))
            || (!headless && output_stream.is_none() && recovery.can_attempt_at(Instant::now()))
            || stream_error_flag.load(Ordering::Acquire);
        let wait_dur = if needs_refill && !hit_decode_or_io_error {
            Duration::from_millis(2)
        } else if needs_active_loop {
            Duration::from_millis(8)
        } else {
            Duration::from_millis(250)
        };
        match cmd_rx.recv_timeout(wait_dur) {
            Ok(cmd) => pending_cmd = Some(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}
