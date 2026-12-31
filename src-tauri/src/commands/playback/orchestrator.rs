use super::apply_play_track_state;
use super::queue::{
    merge_radio_candidates_and_snapshot, next_shuffle_seed, prepare_advance_next_if_current,
};
use crate::audio::cache::CacheLookup;
use crate::audio::engine::AudioCommand;
use crate::config::{
    DoNotTrackConfig, QualityChangerConfig, QualityPreference, SponsorBlockConfig,
};
use crate::models::{
    AudioStreamInfo, PlayerControlsPatch, PlayerStateSnapshot, ResolvedAudioStream, SponsorSegment,
    TrackItem,
};
use crate::plugins::precise_volume::step_volume;
use crate::plugins::sponsorblock;
use crate::state::{SharedAppState, sponsorblock_config_matches};
use crate::ytm;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter};

pub(super) struct ResolvedTrackLoad {
    stream_res: Result<(ResolvedAudioStream, Vec<AudioStreamInfo>), String>,
    local_path: Option<PathBuf>,
    segments: Vec<SponsorSegment>,
    sponsorblock_resolved: bool,
}

pub(super) async fn resolve_track_stream_and_segments(
    state: &SharedAppState,
    video_id: &str,
    quality_cfg: &QualityChangerConfig,
    sb_cfg: &SponsorBlockConfig,
    dnt_cfg: &DoNotTrackConfig,
    cache_enabled: bool,
) -> ResolvedTrackLoad {
    let cache_lookup = if cache_enabled {
        state.audio_cache.get_for_quality(video_id, quality_cfg)
    } else {
        CacheLookup::Miss
    };

    let (stream_res, local_path, segments, sponsorblock_resolved) = match cache_lookup {
        CacheLookup::ExactHit(cached_path, cached_stream) => {
            let prefetched = state.next_prefetch.lock().take_matching(
                video_id,
                quality_cfg.preference.clone(),
                quality_cfg.codec_preference.clone(),
            );
            let (available, segments, sb_resolved) =
                super::prefetch::resolve_exact_cache_hit_payload(&cached_stream, prefetched);
            (
                Ok((cached_stream, available)),
                Some(cached_path),
                segments,
                sb_resolved,
            )
        }
        CacheLookup::StaleQualityHit(fallback_path, fallback_stream) => {
            if let Some(pf) = state.next_prefetch.lock().take_matching(
                video_id,
                quality_cfg.preference.clone(),
                quality_cfg.codec_preference.clone(),
            ) {
                return ResolvedTrackLoad {
                    stream_res: Ok((pf.chosen, pf.available)),
                    local_path: None,
                    segments: pf.segments,
                    sponsorblock_resolved: true,
                };
            }
            let is_logged_in = state.auth.get_state().await.is_logged_in;
            // Attempt live resolution for updated quality/codec; fall back to cached copy if offline.
            let (res, segs) = tokio::join!(
                ytm::resolve_audio_streams(
                    &state.http,
                    &state.rustypipe,
                    video_id,
                    quality_cfg,
                    is_logged_in
                ),
                sponsorblock::fetch_segments(video_id, sb_cfg, dnt_cfg, &state.dnt)
            );
            match res {
                Ok(ok) => (Ok(ok), None, segs, true),
                Err(err) => {
                    tracing::debug!(
                        "Live stream resolution failed for {video_id} ({err}); falling back to cached audio"
                    );
                    let available = vec![fallback_stream.info.clone()];
                    (
                        Ok((fallback_stream, available)),
                        Some(fallback_path),
                        segs,
                        true,
                    )
                }
            }
        }
        CacheLookup::Miss => {
            if let Some(pf) = state.next_prefetch.lock().take_matching(
                video_id,
                quality_cfg.preference.clone(),
                quality_cfg.codec_preference.clone(),
            ) {
                return ResolvedTrackLoad {
                    stream_res: Ok((pf.chosen, pf.available)),
                    local_path: None,
                    segments: pf.segments,
                    sponsorblock_resolved: true,
                };
            }
            let is_logged_in = state.auth.get_state().await.is_logged_in;
            // Resolve adaptive audio streams + SponsorBlock segments in parallel
            let (res, segs) = tokio::join!(
                ytm::resolve_audio_streams(
                    &state.http,
                    &state.rustypipe,
                    video_id,
                    quality_cfg,
                    is_logged_in
                ),
                sponsorblock::fetch_segments(video_id, sb_cfg, dnt_cfg, &state.dnt)
            );
            (res, None, segs, true)
        }
    };

    ResolvedTrackLoad {
        stream_res,
        local_path,
        segments,
        sponsorblock_resolved,
    }
}

struct AudioLoadParams {
    generation: u64,
    stream: ResolvedAudioStream,
    local_path: Option<PathBuf>,
    start_secs: f64,
    auto_play: bool,
    segments: Vec<SponsorSegment>,
}

fn dispatch_audio_load(state: &SharedAppState, params: AudioLoadParams) {
    state.set_has_loaded_stream(true);
    state.audio.send(AudioCommand::SetSponsorSegments {
        generation: params.generation,
        segments: params.segments,
    });
    state.audio.send(AudioCommand::Load {
        generation: params.generation,
        stream: params.stream,
        local_path: params.local_path,
        start_secs: params.start_secs,
        auto_play: params.auto_play,
    });
}

struct ResolvedTrackDispatch {
    generation: u64,
    track: TrackItem,
    chosen: ResolvedAudioStream,
    local_path: Option<PathBuf>,
    start_secs: f64,
    auto_play: bool,
    duration_secs: f64,
    effective_segments: Vec<SponsorSegment>,
    needs_sb_refresh: Option<(SponsorBlockConfig, DoNotTrackConfig, u64)>,
    sponsorblock_resolved: bool,
    sb_cfg: SponsorBlockConfig,
    dnt_cfg: DoNotTrackConfig,
    sb_seq: u64,
    quality_cfg: QualityChangerConfig,
    cache_enabled: bool,
    snap: PlayerStateSnapshot,
}

fn load_resolved_track(app: &AppHandle, state: &SharedAppState, req: ResolvedTrackDispatch) {
    let is_cache_hit = req.local_path.is_some();
    dispatch_audio_load(
        state,
        AudioLoadParams {
            generation: req.generation,
            stream: req.chosen.clone(),
            local_path: req.local_path,
            start_secs: req.start_secs,
            auto_play: req.auto_play,
            segments: req.effective_segments,
        },
    );

    if let Some((fresh_sb, fresh_dnt, fresh_sb_seq)) = req.needs_sb_refresh {
        super::prefetch::spawn_opportunistic_sponsorblock(
            app.clone(),
            state.clone(),
            req.track.video_id.clone(),
            req.generation,
            fresh_sb,
            fresh_dnt,
            fresh_sb_seq,
        );
    } else if is_cache_hit {
        if !req.sponsorblock_resolved {
            super::prefetch::spawn_opportunistic_sponsorblock(
                app.clone(),
                state.clone(),
                req.track.video_id.clone(),
                req.generation,
                req.sb_cfg,
                req.dnt_cfg,
                req.sb_seq,
            );
        }
    } else if req.cache_enabled {
        super::prefetch::spawn_background_cache_download_delayed(
            state,
            req.track.video_id.clone(),
            req.chosen,
            req.quality_cfg,
            Some((std::time::Duration::from_secs(4), req.generation)),
        );
    }

    // Promote Bragi as the active Windows SMTC media session so hardware media keys route here
    state.update_smtc_metadata(&req.track);
    state.update_smtc_playback(req.auto_play, req.start_secs);
    state
        .discord
        .update_track(req.track, req.auto_play, req.start_secs, req.duration_secs);
    state.persist_session_async();
    let _ = app.emit("player:state", req.snap);
}

pub(super) fn enrich_track_and_duration(
    track: &TrackItem,
    chosen_duration_secs: f64,
) -> (TrackItem, f64) {
    let resolved_dur = if chosen_duration_secs > 1.0 {
        chosen_duration_secs
    } else {
        track.duration_secs as f64
    };
    let mut enriched_track = track.clone();
    if enriched_track.duration_secs == 0 && resolved_dur > 1.0 {
        enriched_track.duration_secs = resolved_dur.round() as u32;
    }
    (enriched_track, resolved_dur)
}

pub(super) fn clamp_restored_start_secs(start_secs: f64, final_dur: f64) -> f64 {
    let non_neg = if start_secs.is_finite() {
        start_secs.max(0.0)
    } else {
        0.0
    };
    if final_dur > 3.0 && non_neg >= final_dur - 2.0 {
        0.0
    } else {
        non_neg
    }
}

async fn resolve_and_load_prepared_track(
    app: AppHandle,
    state: SharedAppState,
    track: TrackItem,
    generation: u64,
) -> Result<PlayerStateSnapshot, String> {
    if !ytm::is_valid_youtube_id(&track.video_id) {
        let snap = {
            let mut ps = state.player_state.lock();
            if state.is_playback_generation_current(generation) {
                ps.is_buffering = false;
                ps.is_playing = false;
                ps.error_message = Some("Invalid YouTube video ID".into());
            }
            ps.clone()
        };
        let _ = app.emit("player:state", snap);
        return Err("Invalid YouTube video ID".into());
    }

    let (quality_cfg, sb_cfg, dnt_cfg, cache_enabled, sb_seq) = {
        let cfg = state.config.lock();
        (
            cfg.quality_changer.clone(),
            cfg.sponsorblock.clone(),
            cfg.do_not_track.clone(),
            cfg.audio_cache.enabled,
            state.sponsorblock_seq.load(Ordering::SeqCst),
        )
    };

    let ResolvedTrackLoad {
        stream_res,
        local_path,
        segments,
        sponsorblock_resolved,
    } = resolve_track_stream_and_segments(
        &state,
        &track.video_id,
        &quality_cfg,
        &sb_cfg,
        &dnt_cfg,
        cache_enabled,
    )
    .await;

    if !state.is_playback_generation_current(generation) {
        return Ok(state.player_state.lock().clone());
    }

    // Record blocked YouTube web telemetry pings for transparency (native client sends 0 telemetry!)
    state.dnt.record_telemetry_blocked(3);

    match stream_res {
        Ok((chosen, available)) => {
            let (enriched_track, resolved_dur) =
                enrich_track_and_duration(&track, chosen.duration_secs);

            let (snap, effective_segments, needs_sb_refresh) = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                let (live_sb, live_dnt, live_sb_seq) = {
                    let cfg = state.config.lock();
                    (
                        cfg.sponsorblock.clone(),
                        cfg.do_not_track.clone(),
                        state.sponsorblock_seq.load(Ordering::SeqCst),
                    )
                };
                let sb_still_valid =
                    live_sb_seq == sb_seq && sponsorblock_config_matches(&live_sb, &sb_cfg);
                let (effective_segments, needs_refresh) = if !sb_still_valid {
                    let refresh = if live_sb.enabled && !live_sb.categories.is_empty() {
                        Some((live_sb, live_dnt, live_sb_seq))
                    } else {
                        None
                    };
                    (Vec::new(), refresh)
                } else {
                    (segments, None)
                };
                ps.active_stream = Some(chosen.info.clone());
                ps.available_streams = available;
                ps.sponsor_segments = effective_segments.clone();
                if resolved_dur > 1.0 {
                    ps.duration_secs = resolved_dur;
                    if let Some(ref mut ct) = ps.current_track
                        && ct.duration_secs == 0
                    {
                        ct.duration_secs = resolved_dur.round() as u32;
                    }
                    let q_idx = ps.queue_index;
                    if let Some(q_item) = ps.queue.get_mut(q_idx)
                        && q_item.video_id == enriched_track.video_id
                        && q_item.duration_secs == 0
                    {
                        q_item.duration_secs = resolved_dur.round() as u32;
                    }
                }
                (ps.clone(), effective_segments, needs_refresh)
            };

            if !state.is_playback_generation_current(generation) {
                return Ok(state.player_state.lock().clone());
            }

            load_resolved_track(
                &app,
                &state,
                ResolvedTrackDispatch {
                    generation,
                    track: enriched_track,
                    chosen,
                    local_path,
                    start_secs: 0.0,
                    auto_play: true,
                    duration_secs: resolved_dur,
                    effective_segments,
                    needs_sb_refresh,
                    sponsorblock_resolved,
                    sb_cfg,
                    dnt_cfg,
                    sb_seq,
                    quality_cfg,
                    cache_enabled,
                    snap: snap.clone(),
                },
            );

            // Infinite YouTube Music Auto-Discover Radio:
            // Whenever 4 or fewer tracks remain in Up Next, append related tracks.
            let radio_seed = {
                let ps = state.player_state.lock();
                let remaining = ps.queue.len().saturating_sub(ps.queue_index + 1);
                if remaining <= 4 {
                    ps.queue
                        .last()
                        .map(|t| t.video_id.clone())
                        .or_else(|| Some(track.video_id.clone()))
                } else {
                    None
                }
            };
            if let Some(seed_vid) = radio_seed {
                let st = state.clone();
                let app_h = app.clone();
                tokio::spawn(async move {
                    let Ok(_radio_guard) = st.radio_expand_lock.try_lock() else {
                        return;
                    };
                    if !st.is_playback_generation_current(generation) {
                        return;
                    }
                    let ytm_cookie = st.auth.get_ytm_cookie().await;
                    let related = ytm::fetch_radio_up_next(
                        &st.http,
                        &st.rustypipe,
                        ytm_cookie.as_deref(),
                        &seed_vid,
                    )
                    .await;
                    let (_, snap_opt) =
                        merge_radio_candidates_and_snapshot(&st, generation, related, true);
                    if let Some(snap) = snap_opt {
                        let _ = app_h.emit("player:state", snap);
                    }
                });
            }

            Ok(snap)
        }
        Err(err) => {
            let mut ps = state.player_state.lock();
            if !state.is_playback_generation_current(generation) {
                return Ok(ps.clone());
            }
            ps.is_buffering = false;
            ps.is_playing = false;
            ps.error_message = Some(err.clone());
            let snap = ps.clone();
            drop(ps);
            state.update_smtc_playback(false, snap.position_secs);
            if let Some(ref current) = snap.current_track {
                state.discord.update_track(
                    current.clone(),
                    false,
                    snap.position_secs,
                    snap.duration_secs,
                );
            }
            let _ = app.emit("player:state", snap);
            Err(err)
        }
    }
}

pub(crate) async fn play_track_internal(
    app: AppHandle,
    state: SharedAppState,
    track: TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) -> Result<PlayerStateSnapshot, String> {
    if !ytm::is_valid_youtube_id(&track.video_id) {
        return Err("Invalid YouTube video ID".into());
    }

    // Atomically advance generation and update queue/track state inside ONE critical section
    let (generation, snap) = {
        let mut ps = state.player_state.lock();
        let generation = state.next_playback_generation();
        super::apply_play_track_state(&mut ps, &track, queue, queue_index);
        (generation, ps.clone())
    };
    state.stream_recovery.lock().reset();
    state.set_has_loaded_stream(false);
    state.audio.send(AudioCommand::Stop);
    state.push_recent(track.clone());
    state.update_smtc_metadata(&track);
    let _ = app.emit("player:state", snap);

    resolve_and_load_prepared_track(app, state, track, generation).await
}

const MANUAL_SKIP_SETTLE_DELAY: std::time::Duration = std::time::Duration::from_millis(140);

/// Pure-Rust next-track advancement shared by UI commands, AudioEvent::TrackEnded, SMTC, and System Tray.
pub async fn advance_playback_next(
    app: AppHandle,
    state: SharedAppState,
    from_ended: bool,
    expected_generation: Option<u64>,
) -> Result<PlayerStateSnapshot, String> {
    let has_loaded_stream = state.has_loaded_stream();
    let rng_seed = next_shuffle_seed();

    let prepared = {
        let mut ps = state.player_state.lock();
        let Some(prepared) = prepare_advance_next_if_current(
            &mut ps,
            &state.playback_generation,
            from_ended,
            has_loaded_stream,
            true,
            rng_seed,
            expected_generation,
        ) else {
            return Ok(ps.clone());
        };
        prepared
    };

    match prepared {
        super::queue::PreparedNextAction::RepeatOneWarm {
            track,
            snap,
            duration_secs,
        } => {
            state.audio.send(AudioCommand::Seek(0.0));
            state.audio.send(AudioCommand::Play);
            state.update_smtc_playback(true, 0.0);
            state.discord.update_track(track, true, 0.0, duration_secs);
            let _ = app.emit("player:state", snap.clone());
            Ok(snap)
        }
        super::queue::PreparedNextAction::PlayPrepared {
            track,
            generation,
            snap,
        } => {
            state.set_has_loaded_stream(false);
            state.audio.send(AudioCommand::Stop);
            state.update_smtc_metadata(&track);
            let _ = app.emit("player:state", snap);
            if !from_ended {
                tokio::time::sleep(MANUAL_SKIP_SETTLE_DELAY).await;
                if !state.is_playback_generation_current(generation) {
                    return Ok(state.player_state.lock().clone());
                }
            }
            state.push_recent(track.clone());
            resolve_and_load_prepared_track(app, state, track, generation).await
        }
        super::queue::PreparedNextAction::ExpandRadio { generation, snap } => {
            state.set_has_loaded_stream(false);
            state.audio.send(AudioCommand::Stop);
            let _ = app.emit("player:state", snap);

            let radio_guard = state.radio_expand_lock.lock().await;
            if !state.is_playback_generation_current(generation) {
                return Ok(state.player_state.lock().clone());
            }

            let seed_if_needed = {
                let ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                let next_idx = ps.queue_index.saturating_add(1);
                if next_idx < ps.queue.len() {
                    None
                } else {
                    ps.queue
                        .last()
                        .or(ps.current_track.as_ref())
                        .map(|t| t.video_id.clone())
                }
            };

            if let Some(seed) = seed_if_needed {
                let ytm_cookie = state.auth.get_ytm_cookie().await;
                let related = ytm::fetch_radio_up_next(
                    &state.http,
                    &state.rustypipe,
                    ytm_cookie.as_deref(),
                    &seed,
                )
                .await;
                if !state.is_playback_generation_current(generation) {
                    return Ok(state.player_state.lock().clone());
                }
                let _ = merge_radio_candidates_and_snapshot(&state, generation, related, false);
                if !state.is_playback_generation_current(generation) {
                    return Ok(state.player_state.lock().clone());
                }
            }

            let next_target = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return Ok(ps.clone());
                }
                let next_idx = ps.queue_index.saturating_add(1);
                if let Some(target) = ps.queue.get(next_idx).cloned() {
                    apply_play_track_state(&mut ps, &target, None, Some(next_idx));
                    Some((target, ps.clone()))
                } else {
                    ps.is_buffering = false;
                    ps.is_playing = false;
                    let snap = ps.clone();
                    drop(ps);
                    drop(radio_guard);
                    state.update_smtc_playback(false, snap.position_secs);
                    if let Some(ref track) = snap.current_track {
                        state.discord.update_track(
                            track.clone(),
                            false,
                            snap.position_secs,
                            snap.duration_secs,
                        );
                    }
                    let _ = app.emit("player:state", snap.clone());
                    return Ok(snap);
                }
            };
            drop(radio_guard);

            if let Some((target, next_snap)) = next_target {
                state.push_recent(target.clone());
                state.update_smtc_metadata(&target);
                let _ = app.emit("player:state", next_snap);
                resolve_and_load_prepared_track(app, state, target, generation).await
            } else {
                Ok(state.player_state.lock().clone())
            }
        }
        super::queue::PreparedNextAction::Stop(snap) => {
            if (from_ended || !snap.is_playing)
                && let Some(ref track) = snap.current_track
            {
                state.discord.update_track(
                    track.clone(),
                    false,
                    snap.position_secs,
                    snap.duration_secs,
                );
            }
            Ok(snap)
        }
    }
}

/// Pure-Rust previous-track advancement (rewinds to 0 if not buffering and > 3.5s, otherwise steps back in queue).
pub async fn advance_playback_previous(
    app: AppHandle,
    state: SharedAppState,
) -> Result<PlayerStateSnapshot, String> {
    let has_loaded_stream = state.has_loaded_stream();
    let prepared = {
        let mut ps = state.player_state.lock();
        super::queue::prepare_advance_previous_state(&mut ps, &state.playback_generation)
    };

    match prepared {
        super::queue::PreparedPreviousAction::RewindToStart {
            clamped,
            playing,
            track_opt,
            duration_secs,
            snap,
        } => {
            if has_loaded_stream {
                state.audio.send(AudioCommand::Seek(clamped));
            }
            state.update_smtc_playback(playing, clamped);
            if let Some(track) = track_opt {
                state
                    .discord
                    .update_track(track, playing, clamped, duration_secs);
            }
            state.persist_session_async();
            let _ = app.emit("player:state", snap.clone());
            Ok(snap)
        }
        super::queue::PreparedPreviousAction::PlayPrepared {
            track,
            generation,
            snap,
        } => {
            state.set_has_loaded_stream(false);
            state.audio.send(AudioCommand::Stop);
            state.update_smtc_metadata(&track);
            let _ = app.emit("player:state", snap);
            tokio::time::sleep(MANUAL_SKIP_SETTLE_DELAY).await;
            if !state.is_playback_generation_current(generation) {
                return Ok(state.player_state.lock().clone());
            }
            state.push_recent(track.clone());
            resolve_and_load_prepared_track(app, state, track, generation).await
        }
        super::queue::PreparedPreviousAction::Noop(snap) => Ok(snap),
    }
}

/// Resolve and load a restored paused track from its saved timestamp on the first Play press.
/// Callers must allocate `generation` and snapshot `(track, start_secs)` synchronously under `player_state.lock()`.
pub async fn resume_restored_track(
    app: AppHandle,
    state: SharedAppState,
    track: TrackItem,
    start_secs: f64,
    generation: u64,
) {
    if !state.is_playback_generation_current(generation) {
        return;
    }

    if !ytm::is_valid_youtube_id(&track.video_id) {
        let snap = {
            let mut ps = state.player_state.lock();
            if !state.is_playback_generation_current(generation) {
                return;
            }
            ps.is_buffering = false;
            ps.is_playing = false;
            ps.error_message = Some("Invalid YouTube video ID".into());
            ps.clone()
        };
        let _ = app.emit("player:state", snap);
        return;
    }

    let start_secs = start_secs.max(0.0);
    let (q_cfg, sb_cfg, dnt_cfg, cache_enabled, sb_seq) = {
        let cfg = state.config.lock();
        (
            cfg.quality_changer.clone(),
            cfg.sponsorblock.clone(),
            cfg.do_not_track.clone(),
            cfg.audio_cache.enabled,
            state.sponsorblock_seq.load(Ordering::SeqCst),
        )
    };

    let ResolvedTrackLoad {
        stream_res,
        local_path,
        segments,
        sponsorblock_resolved,
    } = resolve_track_stream_and_segments(
        &state,
        &track.video_id,
        &q_cfg,
        &sb_cfg,
        &dnt_cfg,
        cache_enabled,
    )
    .await;

    if !state.is_playback_generation_current(generation) {
        return;
    }

    match stream_res {
        Ok((chosen, available)) => {
            let final_dur = if chosen.duration_secs > 1.0 {
                chosen.duration_secs
            } else {
                track.duration_secs as f64
            };
            let clamped_start = clamp_restored_start_secs(start_secs, final_dur);

            let (snap, effective_segments, needs_sb_refresh) = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return;
                }
                let (live_sb, live_dnt, live_sb_seq) = {
                    let cfg = state.config.lock();
                    (
                        cfg.sponsorblock.clone(),
                        cfg.do_not_track.clone(),
                        state.sponsorblock_seq.load(Ordering::SeqCst),
                    )
                };
                let sb_still_valid =
                    live_sb_seq == sb_seq && sponsorblock_config_matches(&live_sb, &sb_cfg);
                let (effective_segments, needs_refresh) = if !sb_still_valid {
                    let refresh = if live_sb.enabled && !live_sb.categories.is_empty() {
                        Some((live_sb, live_dnt, live_sb_seq))
                    } else {
                        None
                    };
                    (Vec::new(), refresh)
                } else {
                    (segments, None)
                };
                ps.is_buffering = false;
                ps.is_playing = true;
                ps.position_secs = clamped_start;
                if final_dur > 1.0 {
                    ps.duration_secs = final_dur;
                }
                ps.active_stream = Some(chosen.info.clone());
                ps.available_streams = available;
                ps.sponsor_segments = effective_segments.clone();
                ps.error_message = None;
                (ps.clone(), effective_segments, needs_refresh)
            };

            if !state.is_playback_generation_current(generation) {
                return;
            }
            load_resolved_track(
                &app,
                &state,
                ResolvedTrackDispatch {
                    generation,
                    track,
                    chosen,
                    local_path,
                    start_secs: clamped_start,
                    auto_play: true,
                    duration_secs: snap.duration_secs,
                    effective_segments,
                    needs_sb_refresh,
                    sponsorblock_resolved,
                    sb_cfg,
                    dnt_cfg,
                    sb_seq,
                    quality_cfg: q_cfg,
                    cache_enabled,
                    snap: snap.clone(),
                },
            );
        }
        Err(err) => {
            let snap = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(generation) {
                    return;
                }
                ps.is_buffering = false;
                ps.is_playing = false;
                ps.error_message = Some(err);
                ps.clone()
            };
            state.update_smtc_playback(false, snap.position_secs);
            if let Some(ref current) = snap.current_track {
                state.discord.update_track(
                    current.clone(),
                    false,
                    snap.position_secs,
                    snap.duration_secs,
                );
            }
            let _ = app.emit("player:state", snap);
        }
    }
}

pub struct StreamRecoveryRequest {
    pub track: TrackItem,
    pub resume_secs: f64,
    pub was_playing: bool,
    pub generation: u64,
    pub original_error: String,
    pub plan: crate::state::RecoveryAttemptPlan,
}

/// Transparently recover an interrupted mid-stream HTTP playback failure (e.g., HTTP 403/410
/// URL expiry or GVS cutoff) by checking local disk cache first and otherwise re-resolving
/// with fresh `visitorData`, deprioritized failed tiers, and alternate codec fallback on attempt 2.
pub async fn recover_interrupted_stream(
    app: AppHandle,
    state: SharedAppState,
    req: StreamRecoveryRequest,
) {
    if !state.is_playback_generation_current(req.generation)
        || !ytm::is_valid_youtube_id(&req.track.video_id)
    {
        return;
    }

    tracing::warn!(
        video_id = %req.track.video_id,
        attempt = req.plan.attempt_number,
        resume_secs = req.resume_secs,
        deprioritized = ?req.plan.deprioritized_sources,
        alt_codec_from = ?req.plan.prefer_alternate_codec_from,
        "Attempting mid-stream audio recovery"
    );

    state
        .next_prefetch
        .lock()
        .invalidate_video(&req.track.video_id);

    let (q_cfg, sb_cfg, dnt_cfg, cache_enabled, sb_seq) = {
        let cfg = state.config.lock();
        (
            cfg.quality_changer.clone(),
            cfg.sponsorblock.clone(),
            cfg.do_not_track.clone(),
            cfg.audio_cache.enabled,
            state.sponsorblock_seq.load(Ordering::SeqCst),
        )
    };

    let (stream_res, local_path) = if cache_enabled
        && let CacheLookup::ExactHit(cached_path, cached_stream) = state
            .audio_cache
            .get_for_quality(&req.track.video_id, &q_cfg)
    {
        let available = vec![cached_stream.info.clone()];
        (Ok((cached_stream, available)), Some(cached_path))
    } else {
        let is_logged_in = state.auth.get_state().await.is_logged_in;
        if !state.is_playback_generation_current(req.generation) {
            return;
        }
        let hint = ytm::StreamRecoveryHint {
            deprioritized_sources: req.plan.deprioritized_sources,
            prefer_alternate_codec_from: req.plan.prefer_alternate_codec_from,
            force_fresh_visitor_data: true,
        };
        let res = ytm::resolve_audio_streams_for_recovery(
            &state.http,
            &state.rustypipe,
            &req.track.video_id,
            &q_cfg,
            is_logged_in,
            &hint,
        )
        .await;
        (res, None)
    };

    if !state.is_playback_generation_current(req.generation) {
        return;
    }

    match stream_res {
        Ok((chosen, available)) => {
            let final_dur = if chosen.duration_secs > 1.0 {
                chosen.duration_secs
            } else {
                req.track.duration_secs as f64
            };
            let clamped_start = clamp_restored_start_secs(req.resume_secs, final_dur);

            let (snap, existing_segments) = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(req.generation) {
                    return;
                }
                ps.is_buffering = false;
                ps.is_playing = req.was_playing;
                ps.position_secs = clamped_start;
                if final_dur > 1.0 {
                    ps.duration_secs = final_dur;
                }
                ps.active_stream = Some(chosen.info.clone());
                ps.available_streams = available;
                ps.error_message = None;
                (ps.clone(), ps.sponsor_segments.clone())
            };

            if !state.is_playback_generation_current(req.generation) {
                return;
            }
            load_resolved_track(
                &app,
                &state,
                ResolvedTrackDispatch {
                    generation: req.generation,
                    track: req.track,
                    chosen,
                    local_path,
                    start_secs: clamped_start,
                    auto_play: req.was_playing,
                    duration_secs: snap.duration_secs,
                    effective_segments: existing_segments,
                    needs_sb_refresh: None,
                    sponsorblock_resolved: true,
                    sb_cfg,
                    dnt_cfg,
                    sb_seq,
                    quality_cfg: q_cfg,
                    cache_enabled,
                    snap: snap.clone(),
                },
            );
        }
        Err(err) => {
            let snap = {
                let mut ps = state.player_state.lock();
                if !state.is_playback_generation_current(req.generation) {
                    return;
                }
                ps.is_buffering = false;
                ps.is_playing = false;
                ps.position_secs = req.resume_secs.max(0.0);
                ps.error_message = Some(if err.is_empty() {
                    req.original_error
                } else {
                    format!("Audio stream interrupted and recovery failed: {err}")
                });
                ps.clone()
            };
            if state.is_playback_generation_current(req.generation) {
                state.set_has_loaded_stream(false);
            }
            state.update_smtc_playback(false, snap.position_secs);
            if let Some(ref current) = snap.current_track {
                state.discord.update_track(
                    current.clone(),
                    false,
                    snap.position_secs,
                    snap.duration_secs,
                );
            }
            let _ = app.emit("player:state", snap);
        }
    }
}

pub(crate) fn toggle_play_pause_internal(
    app: &AppHandle,
    state: &SharedAppState,
) -> PlayerControlsPatch {
    let needs_cold_load = !state.has_loaded_stream();
    let (transition, cold_load_generation, patch) = {
        let mut ps = state.player_state.lock();
        let Some(transition) = super::apply_toggle_play_pause_state(&mut ps, needs_cold_load)
        else {
            return ps.controls_patch();
        };
        let cold_gen = if transition.next_playing && needs_cold_load {
            Some(state.next_playback_generation())
        } else {
            if !transition.next_playing && transition.cancelled_buffering {
                let _ = state.next_playback_generation();
            }
            None
        };
        (transition, cold_gen, ps.controls_patch())
    };

    if let Some(generation) = cold_load_generation {
        let app_h = app.clone();
        let st = state.clone();
        let track = transition.track;
        let start_secs = transition.position_secs.max(0.0);
        tauri::async_runtime::spawn(async move {
            resume_restored_track(app_h, st, track, start_secs, generation).await;
        });
    } else {
        state.audio.send(if transition.next_playing {
            AudioCommand::Play
        } else {
            AudioCommand::Pause
        });
        state.update_smtc_playback(transition.next_playing, transition.position_secs);
        state.discord.update_track(
            transition.track,
            transition.next_playing,
            transition.position_secs,
            transition.duration_secs,
        );
        if !transition.next_playing {
            state.persist_session_async();
        }
    }

    let _ = app.emit("player:controls", patch.clone());
    patch
}

pub(crate) fn play_internal(app: &AppHandle, state: &SharedAppState) {
    let needs_cold_load = !state.has_loaded_stream();
    let (cold_load, patch, pos, track_opt, dur) = {
        let mut ps = state.player_state.lock();
        if ps.current_track.is_none() || (ps.is_playing && ps.is_buffering) {
            return;
        }
        ps.is_playing = true;
        let cold_load = if needs_cold_load {
            ps.is_buffering = true;
            ps.error_message = None;
            let generation = state.next_playback_generation();
            ps.current_track
                .clone()
                .map(|track| (track, ps.position_secs.max(0.0), generation))
        } else {
            None
        };
        (
            cold_load,
            ps.controls_patch(),
            ps.position_secs,
            ps.current_track.clone(),
            ps.duration_secs,
        )
    };
    if let Some((track, start_secs, generation)) = cold_load {
        let app_h = app.clone();
        let st = state.clone();
        tauri::async_runtime::spawn(async move {
            resume_restored_track(app_h, st, track, start_secs, generation).await;
        });
    } else {
        state.audio.send(AudioCommand::Play);
        state.update_smtc_playback(true, pos);
        if let Some(track) = track_opt {
            state.discord.update_track(track, true, pos, dur);
        }
    }
    let _ = app.emit("player:controls", patch);
}

pub(crate) fn pause_internal(app: &AppHandle, state: &SharedAppState) {
    let (patch, pos, track_opt, dur) = {
        let mut ps = state.player_state.lock();
        if super::apply_pause_state(&mut ps) {
            let _ = state.next_playback_generation();
        }
        (
            ps.controls_patch(),
            ps.position_secs,
            ps.current_track.clone(),
            ps.duration_secs,
        )
    };
    state.audio.send(AudioCommand::Pause);
    state.update_smtc_playback(false, pos);
    if let Some(track) = track_opt {
        state.discord.update_track(track, false, pos, dur);
    }
    state.persist_session_async();
    let _ = app.emit("player:controls", patch);
}

pub(crate) fn stop_internal(app: &AppHandle, state: &SharedAppState) {
    let _ = state.next_playback_generation();
    state.set_has_loaded_stream(false);
    let patch = {
        let mut ps = state.player_state.lock();
        super::apply_stop_state(&mut ps);
        ps.controls_patch()
    };
    state.audio.send(AudioCommand::Stop);
    state.update_smtc_stopped();
    state.discord.clear();
    state.persist_session_async();
    let _ = app.emit("player:controls", patch);
}

struct SeekOutcomeDispatch {
    clamped: f64,
    playing: bool,
    track_opt: Option<TrackItem>,
    dur: f64,
    patch: PlayerControlsPatch,
}

fn finish_seek(
    app: &AppHandle,
    state: &SharedAppState,
    has_loaded_stream: bool,
    outcome: SeekOutcomeDispatch,
) -> PlayerControlsPatch {
    if has_loaded_stream {
        state.audio.send(AudioCommand::Seek(outcome.clamped));
    }
    state.update_smtc_playback(outcome.playing, outcome.clamped);
    if let Some(track) = outcome.track_opt {
        state
            .discord
            .update_track(track, outcome.playing, outcome.clamped, outcome.dur);
    }
    state.persist_session_async();
    let _ = app.emit("player:controls", outcome.patch.clone());
    outcome.patch
}

pub(crate) fn seek_to_internal(
    app: &AppHandle,
    state: &SharedAppState,
    seconds: f64,
) -> PlayerControlsPatch {
    let has_loaded_stream = state.has_loaded_stream();
    let outcome = {
        let mut ps = state.player_state.lock();
        let (clamped, playing, track_opt, dur) = super::apply_seek_state(&mut ps, seconds);
        SeekOutcomeDispatch {
            clamped,
            playing,
            track_opt,
            dur,
            patch: ps.controls_patch(),
        }
    };
    finish_seek(app, state, has_loaded_stream, outcome)
}

pub(crate) fn seek_to_clamped_internal(
    app: &AppHandle,
    state: &SharedAppState,
    seconds: f64,
) -> PlayerControlsPatch {
    let has_loaded_stream = state.has_loaded_stream();
    let outcome = {
        let mut ps = state.player_state.lock();
        let clamped = super::apply_smtc_set_position(&mut ps, seconds);
        SeekOutcomeDispatch {
            clamped,
            playing: ps.is_playing,
            track_opt: ps.current_track.clone(),
            dur: ps.duration_secs,
            patch: ps.controls_patch(),
        }
    };
    finish_seek(app, state, has_loaded_stream, outcome)
}

pub(crate) fn seek_delta_internal(
    app: &AppHandle,
    state: &SharedAppState,
    delta_secs: f64,
) -> PlayerControlsPatch {
    let has_loaded_stream = state.has_loaded_stream();
    let outcome = {
        let mut ps = state.player_state.lock();
        let clamped = super::apply_smtc_seek_delta(&mut ps, delta_secs);
        SeekOutcomeDispatch {
            clamped,
            playing: ps.is_playing,
            track_opt: ps.current_track.clone(),
            dur: ps.duration_secs,
            patch: ps.controls_patch(),
        }
    };
    finish_seek(app, state, has_loaded_stream, outcome)
}

pub(super) async fn set_track_like_internal(
    state: &SharedAppState,
    video_id: String,
    liked: bool,
) -> Result<bool, String> {
    let Some(cookie) = state.auth.get_ytm_cookie().await else {
        return Err("Sign in with YouTube Music to like songs.".into());
    };
    let dnt_cfg = state.config.lock().do_not_track.clone();
    ytm::set_track_like(&state.http, &cookie, &video_id, liked, &dnt_cfg, &state.dnt).await?;
    state.fetch_cache.lock().invalidate_library();
    Ok(liked)
}

pub(super) fn set_volume_internal(
    app: &AppHandle,
    state: &SharedAppState,
    volume_percent: f32,
    muted: Option<bool>,
) -> PlayerControlsPatch {
    let is_muted = muted.unwrap_or_else(|| state.player_state.lock().is_muted);
    state.apply_volume(volume_percent, is_muted);
    state.schedule_persist_config();
    let patch = state.player_state.lock().controls_patch();
    let _ = app.emit("player:controls", patch.clone());
    patch
}

pub(super) fn step_precise_volume_internal(
    app: &AppHandle,
    state: &SharedAppState,
    increase: bool,
) -> PlayerControlsPatch {
    let (cur, step) = {
        let ps = state.player_state.lock();
        let cfg = state.config.lock();
        (ps.volume_percent, cfg.precise_volume.step_percent)
    };
    let next = step_volume(cur, step, increase);
    state.apply_volume(next, false);
    state.schedule_persist_config();
    let patch = state.player_state.lock().controls_patch();
    let _ = app.emit("volume:hud", next);
    let _ = app.emit("player:controls", patch.clone());
    patch
}

pub(super) fn undo_sponsor_skip_internal(state: &SharedAppState, uuid: String, from_secs: f64) {
    if let Some((clean_uuid, clean_secs)) = super::sanitize_undo_sponsor_skip(uuid, from_secs) {
        let (is_playing, track_opt, dur, clamped_pos) = {
            let mut ps = state.player_state.lock();
            let clamped = if ps.duration_secs > 0.0 {
                clean_secs.min(ps.duration_secs)
            } else {
                clean_secs
            };
            ps.position_secs = clamped;
            (
                ps.is_playing,
                ps.current_track.clone(),
                ps.duration_secs,
                clamped,
            )
        };
        state.audio.send(AudioCommand::UndoSponsorSkip {
            uuid: clean_uuid,
            seek_to_secs: clamped_pos,
        });
        state.update_smtc_playback(is_playing, clamped_pos);
        if let Some(track) = track_opt {
            state
                .discord
                .update_track(track, is_playing, clamped_pos, dur);
        }
    }
}

pub(super) async fn switch_audio_quality_internal(
    app: &AppHandle,
    state: &SharedAppState,
    preference: QualityPreference,
) -> Result<PlayerStateSnapshot, String> {
    let (switch_seq, q_cfg, updated_cfg) = {
        let mut cfg = state.config.lock();
        cfg.quality_changer.preference = preference;
        let seq = state.quality_switch_seq.fetch_add(1, Ordering::SeqCst) + 1;
        (seq, cfg.quality_changer.clone(), cfg.clone())
    };
    state.next_prefetch.lock().clear();
    state.persist_config_async();
    let _ = app.emit("config:updated", updated_cfg);

    let track_opt = state.player_state.lock().current_track.clone();

    if let Some(track) = track_opt {
        if !ytm::is_valid_youtube_id(&track.video_id) {
            return Err("Invalid YouTube video ID".into());
        }
        let before_generation = state.current_playback_generation();
        let is_logged_in = state.auth.get_state().await.is_logged_in;
        if state.quality_switch_seq.load(Ordering::SeqCst) != switch_seq
            || !state.is_playback_generation_current(before_generation)
        {
            return Ok(state.player_state.lock().clone());
        }
        let stream_res = ytm::resolve_audio_streams(
            &state.http,
            &state.rustypipe,
            &track.video_id,
            &q_cfg,
            is_logged_in,
        )
        .await;

        if state.quality_switch_seq.load(Ordering::SeqCst) != switch_seq
            || !state.is_playback_generation_current(before_generation)
        {
            return Ok(state.player_state.lock().clone());
        }

        match stream_res {
            Ok((chosen, available)) => {
                let (next_generation, live_pos, was_playing, sponsor_segments) = {
                    let mut ps = state.player_state.lock();
                    if state.quality_switch_seq.load(Ordering::SeqCst) != switch_seq
                        || ps
                            .current_track
                            .as_ref()
                            .is_none_or(|t| t.video_id != track.video_id)
                    {
                        return Ok(ps.clone());
                    }
                    let Some(next_generation) =
                        state.advance_playback_generation_if_current(before_generation)
                    else {
                        return Ok(ps.clone());
                    };
                    ps.active_stream = Some(chosen.info.clone());
                    ps.available_streams = available;
                    (
                        next_generation,
                        ps.position_secs,
                        ps.is_playing,
                        ps.sponsor_segments.clone(),
                    )
                };
                let cache_enabled = state.config.lock().audio_cache.enabled;
                if state.quality_switch_seq.load(Ordering::SeqCst) != switch_seq
                    || !state.is_playback_generation_current(next_generation)
                {
                    return Ok(state.player_state.lock().clone());
                }
                dispatch_audio_load(
                    state,
                    AudioLoadParams {
                        generation: next_generation,
                        stream: chosen.clone(),
                        local_path: None,
                        start_secs: live_pos,
                        auto_play: was_playing,
                        segments: sponsor_segments,
                    },
                );
                if cache_enabled {
                    super::prefetch::spawn_background_cache_download_delayed(
                        state,
                        track.video_id.clone(),
                        chosen,
                        q_cfg,
                        Some((std::time::Duration::from_secs(4), next_generation)),
                    );
                }
            }
            Err(err) => {
                return Err(format!(
                    "Saved quality preference, but stream reload failed: {err}"
                ));
            }
        }
    }

    let snap = state.player_state.lock().clone();
    let _ = app.emit("player:state", snap.clone());
    Ok(snap)
}

pub(super) fn set_repeat_shuffle_internal(
    app: &AppHandle,
    state: &SharedAppState,
    repeat_mode: Option<String>,
    shuffle: Option<bool>,
) -> PlayerStateSnapshot {
    {
        let mut ps = state.player_state.lock();
        super::apply_repeat_shuffle_state(&mut ps, repeat_mode, shuffle);
    }
    let snap = state.player_state.lock().clone();
    state.persist_session_async();
    let _ = app.emit("player:state", snap.clone());
    snap
}
