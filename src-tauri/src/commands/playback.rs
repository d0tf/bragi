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
use crate::state::{
    SharedAppState, SponsorBlockRefreshGuard, should_apply_sponsorblock_segments,
    sponsorblock_config_matches,
};
use crate::ytm;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, State};

// --- Playback, Queue, Quality Changer, Precise Volume & SponsorBlock ---

fn apply_play_track_state(
    ps: &mut PlayerStateSnapshot,
    track: &TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) {
    ps.current_track = Some(track.clone());
    ps.is_buffering = true;
    ps.is_playing = true;
    ps.position_secs = 0.0;
    ps.duration_secs = track.duration_secs as f64;
    ps.error_message = None;
    ps.sponsor_segments.clear();
    if let Some(q) = queue {
        if q.is_empty() {
            ps.queue = vec![track.clone()];
            ps.queue_index = 0;
        } else {
            let max_idx = q.len() - 1;
            ps.queue = q;
            ps.queue_index = queue_index.unwrap_or(0).min(max_idx);
        }
    } else if ps.queue.is_empty() {
        ps.queue = vec![track.clone()];
        ps.queue_index = 0;
    } else if let Some(idx) = queue_index {
        ps.queue_index = idx.min(ps.queue.len() - 1);
    }
}

pub(crate) struct TogglePlayPauseTransition {
    pub next_playing: bool,
    pub cancelled_buffering: bool,
    pub track: TrackItem,
    pub position_secs: f64,
    pub duration_secs: f64,
}

pub(crate) fn apply_toggle_play_pause_state(
    ps: &mut PlayerStateSnapshot,
    needs_cold_load: bool,
) -> Option<TogglePlayPauseTransition> {
    let track = ps.current_track.clone()?;
    let was_buffering = ps.is_buffering;
    ps.is_playing = !ps.is_playing;
    let mut cancelled_buffering = false;
    if ps.is_playing && needs_cold_load {
        ps.is_buffering = true;
        ps.error_message = None;
    } else if !ps.is_playing && was_buffering {
        ps.is_buffering = false;
        cancelled_buffering = true;
    }
    Some(TogglePlayPauseTransition {
        next_playing: ps.is_playing,
        cancelled_buffering,
        track,
        position_secs: ps.position_secs,
        duration_secs: ps.duration_secs,
    })
}

/// Pause playback cleanly; returns `true` when an in-flight buffering load was cancelled.
pub(crate) fn apply_pause_state(ps: &mut PlayerStateSnapshot) -> bool {
    let cancelled_buffering = ps.is_buffering;
    ps.is_playing = false;
    ps.is_buffering = false;
    cancelled_buffering
}

/// Reset playback state after an explicit Stop command (`AudioCommand::Stop`).
pub(crate) fn apply_stop_state(ps: &mut PlayerStateSnapshot) {
    ps.is_playing = false;
    ps.is_buffering = false;
    ps.position_secs = 0.0;
}

pub(crate) fn apply_smtc_set_position(ps: &mut PlayerStateSnapshot, secs: f64) -> f64 {
    let clamped = if secs.is_finite() {
        secs.clamp(0.0, ps.duration_secs.max(0.0))
    } else {
        0.0
    };
    ps.position_secs = clamped;
    clamped
}

pub(crate) fn apply_smtc_seek_delta(ps: &mut PlayerStateSnapshot, delta_secs: f64) -> f64 {
    let next = if delta_secs.is_finite() {
        ps.position_secs + delta_secs
    } else {
        ps.position_secs
    };
    apply_smtc_set_position(ps, next)
}

fn apply_seek_state(
    ps: &mut PlayerStateSnapshot,
    seconds: f64,
) -> (f64, bool, Option<TrackItem>, f64) {
    let clamped = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    ps.position_secs = clamped;
    (
        clamped,
        ps.is_playing,
        ps.current_track.clone(),
        ps.duration_secs,
    )
}

fn apply_repeat_shuffle_state(
    ps: &mut PlayerStateSnapshot,
    repeat_mode: Option<String>,
    shuffle: Option<bool>,
) {
    if let Some(r) = repeat_mode {
        let normalized = r.trim().to_ascii_lowercase();
        if matches!(normalized.as_str(), "off" | "all" | "one") {
            ps.repeat_mode = normalized;
        }
    }
    if let Some(s) = shuffle {
        ps.shuffle = s;
    }
}

fn sanitize_undo_sponsor_skip(uuid: String, from_secs: f64) -> Option<(String, f64)> {
    let trimmed = uuid.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || !from_secs.is_finite() || from_secs < 0.0 {
        return None;
    }
    Some((trimmed.to_string(), from_secs))
}

fn apply_enqueue_track(ps: &mut PlayerStateSnapshot, track: TrackItem, play_next: bool) {
    if ps.queue.is_empty() {
        ps.queue.push(track);
        ps.queue_index = 0;
    } else if play_next {
        let insert_idx = (ps.queue_index + 1).min(ps.queue.len());
        ps.queue.insert(insert_idx, track);
    } else {
        ps.queue.push(track);
    }
}

fn apply_remove_from_queue(ps: &mut PlayerStateSnapshot, index: usize) -> bool {
    if index >= ps.queue.len() || index == ps.queue_index {
        return false;
    }
    ps.queue.remove(index);
    if index < ps.queue_index {
        ps.queue_index -= 1;
    }
    true
}

fn apply_reorder_queue(ps: &mut PlayerStateSnapshot, from_index: usize, to_index: usize) -> bool {
    if from_index >= ps.queue.len() || to_index >= ps.queue.len() || from_index == to_index {
        return false;
    }
    let item = ps.queue.remove(from_index);
    ps.queue.insert(to_index, item);
    if ps.queue_index == from_index {
        ps.queue_index = to_index;
    } else if from_index < ps.queue_index && ps.queue_index <= to_index {
        ps.queue_index -= 1;
    } else if to_index <= ps.queue_index && ps.queue_index < from_index {
        ps.queue_index += 1;
    }
    true
}

fn apply_clear_upcoming_queue(ps: &mut PlayerStateSnapshot) -> bool {
    if ps.queue.is_empty() {
        return false;
    }
    let keep_len = (ps.queue_index + 1).min(ps.queue.len());
    if ps.queue.len() <= keep_len {
        return false;
    }
    ps.queue.truncate(keep_len);
    true
}

struct ResolvedTrackLoad {
    stream_res: Result<(ResolvedAudioStream, Vec<AudioStreamInfo>), String>,
    local_path: Option<PathBuf>,
    segments: Vec<SponsorSegment>,
    sponsorblock_resolved: bool,
}

fn resolve_exact_cache_hit_payload(
    cached_stream: &ResolvedAudioStream,
    prefetched: Option<crate::state::PrefetchedTrack>,
) -> (Vec<AudioStreamInfo>, Vec<SponsorSegment>, bool) {
    match prefetched {
        Some(pf) => {
            let available = if pf.available.is_empty() {
                vec![cached_stream.info.clone()]
            } else {
                pf.available
            };
            (available, pf.segments, true)
        }
        None => (vec![cached_stream.info.clone()], Vec::new(), false),
    }
}

async fn resolve_track_stream_and_segments(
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
                resolve_exact_cache_hit_payload(&cached_stream, prefetched);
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

fn spawn_background_cache_download(
    state: &SharedAppState,
    video_id: String,
    stream: ResolvedAudioStream,
    quality_cfg: QualityChangerConfig,
) {
    if stream.url.is_empty() {
        return;
    }
    let Some(guard) = state.audio_cache.try_begin_download(&video_id) else {
        return;
    };
    let cache = state.audio_cache.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        cache
            .download_and_store(
                video_id,
                stream,
                quality_cfg.preference,
                quality_cfg.codec_preference,
            )
            .await;
    });
}

struct PrefetchInFlightGuard {
    state: SharedAppState,
    generation: u64,
    epoch: u64,
    video_id: String,
}

impl Drop for PrefetchInFlightGuard {
    fn drop(&mut self) {
        self.state.next_prefetch.lock().clear_in_flight_if_matches(
            self.generation,
            self.epoch,
            &self.video_id,
        );
    }
}

/// Triggered from `AudioEvent::Position` on the dedicated OS audio thread (`bragi-audio-engine`).
/// Must never perform blocking disk/network I/O or call `tokio::spawn` directly on the audio thread.
pub(crate) fn maybe_spawn_next_track_prefetch(
    state: &SharedAppState,
    generation: u64,
    video_id: String,
) {
    if !state.is_playback_generation_current(generation) || !ytm::is_valid_youtube_id(&video_id) {
        return;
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

    let Some(started_epoch) = state.next_prefetch.lock().begin_attempt(
        generation,
        &video_id,
        quality_cfg.preference.clone(),
        quality_cfg.codec_preference.clone(),
    ) else {
        return;
    };

    let st = state.clone();
    tauri::async_runtime::spawn(async move {
        let _in_flight_guard = PrefetchInFlightGuard {
            state: st.clone(),
            generation,
            epoch: started_epoch,
            video_id: video_id.clone(),
        };

        if !st.is_playback_generation_current(generation) {
            return;
        }

        // Check local cache via a read-only blocking probe so we neither hold up the async worker
        // nor mutate LRU timestamps / index.json for an upcoming track that may never play.
        if cache_enabled {
            let cache_probe = st.audio_cache.clone();
            let vid_probe = video_id.clone();
            let q_probe = quality_cfg.clone();
            let already_cached = tokio::task::spawn_blocking(move || {
                cache_probe.has_exact_quality(&vid_probe, &q_probe)
            })
            .await
            .unwrap_or(false);
            if !st.is_playback_generation_current(generation) {
                return;
            }
            if already_cached {
                // Suppress remaining 12 Hz ticks for this (generation, epoch, video_id)
                // so an already-cached next track does not trigger repeated disk metadata checks.
                let mut pf = st.next_prefetch.lock();
                if st.is_playback_generation_current(generation) {
                    pf.finish_suppressed(generation, started_epoch, &video_id);
                }
                return;
            }
        }

        if !st.is_playback_generation_current(generation) {
            return;
        }

        let is_logged_in = st.auth.get_state().await.is_logged_in;
        if !st.is_playback_generation_current(generation) {
            return;
        }

        let (stream_res, segments) = tokio::join!(
            ytm::resolve_audio_streams(
                &st.http,
                &st.rustypipe,
                &video_id,
                &quality_cfg,
                is_logged_in
            ),
            sponsorblock::fetch_segments(&video_id, &sb_cfg, &dnt_cfg, &st.dnt)
        );

        if !st.is_playback_generation_current(generation) {
            return;
        }

        let quality_matches = {
            let cfg = st.config.lock();
            cfg.quality_changer.preference == quality_cfg.preference
                && cfg.quality_changer.codec_preference == quality_cfg.codec_preference
                && cfg.quality_changer.yt_dlp_path == quality_cfg.yt_dlp_path
                && st.sponsorblock_seq.load(Ordering::SeqCst) == sb_seq
                && sponsorblock_config_matches(&cfg.sponsorblock, &sb_cfg)
        };
        if !quality_matches {
            return;
        }

        match stream_res {
            Ok((chosen, available)) => {
                let prefetched = crate::state::PrefetchedTrack {
                    video_id: video_id.clone(),
                    quality_pref: quality_cfg.preference.clone(),
                    codec_pref: quality_cfg.codec_preference.clone(),
                    chosen: chosen.clone(),
                    available,
                    segments,
                    fetched_at: std::time::Instant::now(),
                };
                let stored = {
                    let mut pf = st.next_prefetch.lock();
                    if st.is_playback_generation_current(generation) {
                        pf.finish_ready(generation, started_epoch, prefetched)
                    } else {
                        false
                    }
                };
                let cache_still_enabled = st.config.lock().audio_cache.enabled;
                if stored && cache_still_enabled && st.is_playback_generation_current(generation) {
                    spawn_background_cache_download(&st, video_id, chosen, quality_cfg);
                }
            }
            Err(_) => {
                // Suppress remaining 12 Hz ticks in this (generation, epoch, video_id)
                // so offline or unplayable next tracks do not cause a retry storm.
                let mut pf = st.next_prefetch.lock();
                if st.is_playback_generation_current(generation) {
                    pf.finish_suppressed(generation, started_epoch, &video_id);
                }
            }
        }
    });
}

fn spawn_opportunistic_sponsorblock(
    app: AppHandle,
    state: SharedAppState,
    video_id: String,
    generation: u64,
    sb_cfg: SponsorBlockConfig,
    dnt_cfg: DoNotTrackConfig,
    sb_seq: u64,
) {
    if !sb_cfg.enabled || sb_cfg.categories.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let segments = sponsorblock::fetch_segments(&video_id, &sb_cfg, &dnt_cfg, &state.dnt).await;
        if segments.is_empty()
            || state.sponsorblock_seq.load(Ordering::SeqCst) != sb_seq
            || !state.is_playback_generation_current(generation)
        {
            return;
        }
        let snap = {
            let mut ps = state.player_state.lock();
            let live_sb = state.config.lock().sponsorblock.clone();
            if !should_apply_sponsorblock_segments(
                &ps,
                &state.playback_generation,
                &state.sponsorblock_seq,
                &live_sb,
                &SponsorBlockRefreshGuard {
                    expected_generation: generation,
                    expected_sb_seq: sb_seq,
                    video_id: &video_id,
                    snapshot_sb: &sb_cfg,
                },
            ) {
                return;
            }
            ps.sponsor_segments = segments.clone();
            state.audio.send(AudioCommand::SetSponsorSegments {
                generation,
                segments,
            });
            ps.clone()
        };
        let _ = app.emit("player:state", snap);
    });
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
            auto_play: true,
            segments: req.effective_segments,
        },
    );

    if let Some((fresh_sb, fresh_dnt, fresh_sb_seq)) = req.needs_sb_refresh {
        spawn_opportunistic_sponsorblock(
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
            spawn_opportunistic_sponsorblock(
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
        spawn_background_cache_download(
            state,
            req.track.video_id.clone(),
            req.chosen,
            req.quality_cfg,
        );
    }

    // Promote Bragi as the active Windows SMTC media session so hardware media keys route here
    state.update_smtc_metadata(&req.track);
    state.update_smtc_playback(true, req.start_secs);
    state
        .discord
        .update_track(req.track, true, req.start_secs, req.duration_secs);
    state.persist_session_async();
    let _ = app.emit("player:state", req.snap);
}

fn enrich_track_and_duration(track: &TrackItem, chosen_duration_secs: f64) -> (TrackItem, f64) {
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

fn clamp_restored_start_secs(start_secs: f64, final_dur: f64) -> f64 {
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

#[tauri::command]
pub fn get_player_state(state: State<'_, SharedAppState>) -> PlayerStateSnapshot {
    state.player_state.lock().clone()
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
                    if let Some(ref mut ct) = ps.current_track {
                        if ct.duration_secs == 0 {
                            ct.duration_secs = resolved_dur.round() as u32;
                        }
                    }
                    let q_idx = ps.queue_index;
                    if let Some(q_item) = ps.queue.get_mut(q_idx) {
                        if q_item.video_id == enriched_track.video_id && q_item.duration_secs == 0 {
                            q_item.duration_secs = resolved_dur.round() as u32;
                        }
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
        apply_play_track_state(&mut ps, &track, queue, queue_index);
        (generation, ps.clone())
    };
    state.set_has_loaded_stream(false);
    state.audio.send(AudioCommand::Stop);
    state.push_recent(track.clone());
    state.update_smtc_metadata(&track);
    let _ = app.emit("player:state", snap);

    resolve_and_load_prepared_track(app, state, track, generation).await
}

#[tauri::command]
pub async fn play_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    track: TrackItem,
    queue: Option<Vec<TrackItem>>,
    queue_index: Option<usize>,
) -> Result<PlayerStateSnapshot, String> {
    play_track_internal(app, state.inner().clone(), track, queue, queue_index).await
}

fn merge_radio_tracks_into_queue(
    queue: &mut Vec<TrackItem>,
    existing_snapshot: &[TrackItem],
    surviving: Vec<TrackItem>,
) -> usize {
    let queue_unchanged = queue.len() == existing_snapshot.len()
        && queue
            .iter()
            .zip(existing_snapshot.iter())
            .all(|(a, b)| a.video_id == b.video_id);
    if queue_unchanged {
        let count = surviving.len();
        queue.extend(surviving);
        count
    } else {
        let filtered = ytm::dedupe_radio_candidates(queue, surviving);
        let count = filtered.len();
        queue.extend(filtered);
        count
    }
}

fn merge_radio_candidates_and_snapshot(
    state: &SharedAppState,
    expected_generation: u64,
    related: Vec<TrackItem>,
    with_snapshot: bool,
) -> (usize, Option<PlayerStateSnapshot>) {
    if related.is_empty() {
        return (0, None);
    }
    let existing_snapshot = {
        let ps = state.player_state.lock();
        if !state.is_playback_generation_current(expected_generation) {
            return (0, None);
        }
        ps.queue.clone()
    };

    let surviving = ytm::dedupe_radio_candidates(&existing_snapshot, related);
    if surviving.is_empty() {
        return (0, None);
    }

    let mut ps = state.player_state.lock();
    if !state.is_playback_generation_current(expected_generation) {
        return (0, None);
    }
    let added = merge_radio_tracks_into_queue(&mut ps.queue, &existing_snapshot, surviving);
    let snap = if added > 0 && with_snapshot {
        Some(ps.clone())
    } else {
        None
    };
    (added, snap)
}

pub(crate) async fn load_more_radio_internal(
    app: AppHandle,
    state: SharedAppState,
) -> Result<PlayerStateSnapshot, String> {
    let _radio_guard = state.radio_expand_lock.lock().await;
    let (generation, seed_vid) = {
        let ps = state.player_state.lock();
        let seed = ps
            .queue
            .last()
            .or(ps.current_track.as_ref())
            .map(|t| t.video_id.clone());
        (state.current_playback_generation(), seed)
    };
    let Some(seed) = seed_vid else {
        return Ok(state.player_state.lock().clone());
    };

    let ytm_cookie = state.auth.get_ytm_cookie().await;
    let related =
        ytm::fetch_radio_up_next(&state.http, &state.rustypipe, ytm_cookie.as_deref(), &seed).await;

    let (_, snap_opt) = merge_radio_candidates_and_snapshot(&state, generation, related, true);
    let snap = match snap_opt {
        Some(s) => {
            let _ = app.emit("player:state", s.clone());
            s
        }
        None => state.player_state.lock().clone(),
    };
    Ok(snap)
}

/// Manually or automatically discover & append fresh YouTube Music Radio tracks to Up Next.
#[tauri::command]
pub async fn load_more_radio(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    load_more_radio_internal(app, state.inner().clone()).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextQueueAction {
    PlayIndex(usize),
    ExpandRadio,
    Stop,
}

static SHUFFLE_SEED_COUNTER: AtomicU64 = AtomicU64::new(1);

fn next_shuffle_seed() -> u64 {
    let seq = SHUFFLE_SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut z = nanos.wrapping_add(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub(crate) fn select_next_queue_index(
    queue_len: usize,
    queue_index: usize,
    shuffle: bool,
    repeat_mode: &str,
    auto_discover_radio: bool,
    rng_seed: u64,
) -> NextQueueAction {
    if queue_len == 0 {
        return NextQueueAction::Stop;
    }
    if shuffle && queue_len > 1 {
        let cur = queue_index.min(queue_len - 1);
        let mut candidate = (rng_seed as usize) % queue_len;
        if candidate == cur {
            candidate = (candidate + 1) % queue_len;
        }
        return NextQueueAction::PlayIndex(candidate);
    }
    let next_idx = queue_index.saturating_add(1);
    if next_idx < queue_len {
        return NextQueueAction::PlayIndex(next_idx);
    }
    if repeat_mode == "all" {
        return NextQueueAction::PlayIndex(0);
    }
    if auto_discover_radio {
        return NextQueueAction::ExpandRadio;
    }
    NextQueueAction::Stop
}

pub(crate) fn select_prev_queue_index(
    queue_len: usize,
    queue_index: usize,
    repeat_mode: &str,
) -> Option<usize> {
    if queue_len == 0 {
        return None;
    }
    let cur = queue_index.min(queue_len - 1);
    if cur > 0 {
        Some(cur - 1)
    } else if repeat_mode == "all" {
        Some(queue_len - 1)
    } else {
        Some(0)
    }
}

pub(crate) fn should_rewind_instead_of_previous(is_buffering: bool, position_secs: f64) -> bool {
    !is_buffering && position_secs > 3.5
}

enum PreparedNextAction {
    RepeatOneWarm {
        track: TrackItem,
        snap: PlayerStateSnapshot,
        duration_secs: f64,
    },
    PlayPrepared {
        track: TrackItem,
        generation: u64,
        snap: PlayerStateSnapshot,
    },
    ExpandRadio {
        generation: u64,
        snap: PlayerStateSnapshot,
    },
    Stop(PlayerStateSnapshot),
}

fn prepare_advance_next_state(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
    from_ended: bool,
    has_loaded_stream: bool,
    auto_discover: bool,
    rng_seed: u64,
) -> PreparedNextAction {
    if from_ended && ps.repeat_mode == "one" {
        if let Some(track) = ps.current_track.clone() {
            if has_loaded_stream {
                ps.is_playing = true;
                ps.is_buffering = false;
                ps.position_secs = 0.0;
                return PreparedNextAction::RepeatOneWarm {
                    track,
                    snap: ps.clone(),
                    duration_secs: ps.duration_secs,
                };
            }
            let generation = playback_generation.next();
            let idx = ps.queue_index;
            apply_play_track_state(ps, &track, None, Some(idx));
            return PreparedNextAction::PlayPrepared {
                track,
                generation,
                snap: ps.clone(),
            };
        }
    }

    match select_next_queue_index(
        ps.queue.len(),
        ps.queue_index,
        ps.shuffle,
        &ps.repeat_mode,
        auto_discover,
        rng_seed,
    ) {
        NextQueueAction::PlayIndex(target_idx) => {
            if let Some(target) = ps.queue.get(target_idx).cloned() {
                let generation = playback_generation.next();
                apply_play_track_state(ps, &target, None, Some(target_idx));
                PreparedNextAction::PlayPrepared {
                    track: target,
                    generation,
                    snap: ps.clone(),
                }
            } else {
                PreparedNextAction::Stop(ps.clone())
            }
        }
        NextQueueAction::ExpandRadio => {
            let generation = playback_generation.next();
            ps.is_buffering = true;
            ps.is_playing = true;
            ps.position_secs = 0.0;
            ps.error_message = None;
            PreparedNextAction::ExpandRadio {
                generation,
                snap: ps.clone(),
            }
        }
        NextQueueAction::Stop => PreparedNextAction::Stop(ps.clone()),
    }
}

enum PreparedPreviousAction {
    RewindToStart {
        clamped: f64,
        playing: bool,
        track_opt: Option<TrackItem>,
        duration_secs: f64,
        snap: PlayerStateSnapshot,
    },
    PlayPrepared {
        track: TrackItem,
        generation: u64,
        snap: PlayerStateSnapshot,
    },
    Noop(PlayerStateSnapshot),
}

fn prepare_advance_previous_state(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
) -> PreparedPreviousAction {
    if should_rewind_instead_of_previous(ps.is_buffering, ps.position_secs) {
        let (clamped, playing, track_opt, duration_secs) = apply_seek_state(ps, 0.0);
        return PreparedPreviousAction::RewindToStart {
            clamped,
            playing,
            track_opt,
            duration_secs,
            snap: ps.clone(),
        };
    }

    let Some(prev_idx) = select_prev_queue_index(ps.queue.len(), ps.queue_index, &ps.repeat_mode)
    else {
        return PreparedPreviousAction::Noop(ps.clone());
    };
    let Some(target) = ps.queue.get(prev_idx).cloned() else {
        return PreparedPreviousAction::Noop(ps.clone());
    };
    let generation = playback_generation.next();
    apply_play_track_state(ps, &target, None, Some(prev_idx));
    PreparedPreviousAction::PlayPrepared {
        track: target,
        generation,
        snap: ps.clone(),
    }
}

fn prepare_advance_next_if_current(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
    from_ended: bool,
    has_loaded_stream: bool,
    auto_discover: bool,
    rng_seed: u64,
    expected_generation: Option<u64>,
) -> Option<PreparedNextAction> {
    if expected_generation.is_some_and(|g| !playback_generation.is_current(g)) {
        return None;
    }
    Some(prepare_advance_next_state(
        ps,
        playback_generation,
        from_ended,
        has_loaded_stream,
        auto_discover,
        rng_seed,
    ))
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
        PreparedNextAction::RepeatOneWarm {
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
        PreparedNextAction::PlayPrepared {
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
        PreparedNextAction::ExpandRadio { generation, snap } => {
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
        PreparedNextAction::Stop(snap) => {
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
        prepare_advance_previous_state(&mut ps, &state.playback_generation)
    };

    match prepared {
        PreparedPreviousAction::RewindToStart {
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
        PreparedPreviousAction::PlayPrepared {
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
        PreparedPreviousAction::Noop(snap) => Ok(snap),
    }
}

#[tauri::command]
pub async fn play_next_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    advance_playback_next(app, state.inner().clone(), false, None).await
}

#[tauri::command]
pub async fn play_previous_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    advance_playback_previous(app, state.inner().clone()).await
}

#[tauri::command]
pub fn enqueue_track(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    track: TrackItem,
    play_next: bool,
) -> Result<PlayerStateSnapshot, String> {
    if !ytm::is_valid_youtube_id(&track.video_id) {
        return Err("Invalid YouTube video ID".into());
    }
    let snap = {
        let mut ps = state.player_state.lock();
        apply_enqueue_track(&mut ps, track, play_next);
        ps.clone()
    };
    state.persist_session_async();
    let _ = app.emit("player:state", snap.clone());
    Ok(snap)
}

#[tauri::command]
pub fn remove_from_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    index: usize,
) -> PlayerStateSnapshot {
    let (mutated, snap) = {
        let mut ps = state.player_state.lock();
        let mutated = apply_remove_from_queue(&mut ps, index);
        (mutated, ps.clone())
    };
    if mutated {
        state.persist_session_async();
        let _ = app.emit("player:state", snap.clone());
    }
    snap
}

#[tauri::command]
pub fn reorder_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    from_index: usize,
    to_index: usize,
) -> PlayerStateSnapshot {
    let (mutated, snap) = {
        let mut ps = state.player_state.lock();
        let mutated = apply_reorder_queue(&mut ps, from_index, to_index);
        (mutated, ps.clone())
    };
    if mutated {
        state.persist_session_async();
        let _ = app.emit("player:state", snap.clone());
    }
    snap
}

#[tauri::command]
pub fn clear_upcoming_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> PlayerStateSnapshot {
    let (mutated, snap) = {
        let mut ps = state.player_state.lock();
        let mutated = apply_clear_upcoming_queue(&mut ps);
        (mutated, ps.clone())
    };
    if mutated {
        state.persist_session_async();
        let _ = app.emit("player:state", snap.clone());
    }
    snap
}

/// Like or unlike a track directly on YouTube Music (`WEB_REMIX`).
#[tauri::command]
pub async fn set_track_like(
    state: State<'_, SharedAppState>,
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

pub(crate) fn toggle_play_pause_internal(
    app: &AppHandle,
    state: &SharedAppState,
) -> PlayerControlsPatch {
    let needs_cold_load = !state.has_loaded_stream();
    let (transition, cold_load_generation, patch) = {
        let mut ps = state.player_state.lock();
        let Some(transition) = apply_toggle_play_pause_state(&mut ps, needs_cold_load) else {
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
        if apply_pause_state(&mut ps) {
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
        apply_stop_state(&mut ps);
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
        let (clamped, playing, track_opt, dur) = apply_seek_state(&mut ps, seconds);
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
        let clamped = apply_smtc_set_position(&mut ps, seconds);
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
        let clamped = apply_smtc_seek_delta(&mut ps, delta_secs);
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

#[tauri::command]
pub fn toggle_play_pause(app: AppHandle, state: State<'_, SharedAppState>) -> PlayerControlsPatch {
    toggle_play_pause_internal(&app, state.inner())
}

#[tauri::command]
pub fn seek_to(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    seconds: f64,
) -> PlayerControlsPatch {
    seek_to_internal(&app, state.inner(), seconds)
}

#[tauri::command]
pub fn set_volume(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    volume_percent: f32,
    muted: Option<bool>,
) -> PlayerControlsPatch {
    let is_muted = muted.unwrap_or_else(|| state.player_state.lock().is_muted);
    state.apply_volume(volume_percent, is_muted);
    state.inner().schedule_persist_config();
    let patch = state.player_state.lock().controls_patch();
    let _ = app.emit("player:controls", patch.clone());
    patch
}

#[tauri::command]
pub fn step_precise_volume(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    increase: bool,
) -> PlayerControlsPatch {
    let (cur, step) = {
        let ps = state.player_state.lock();
        let cfg = state.config.lock();
        (ps.volume_percent, cfg.precise_volume.step_percent)
    };
    let next = step_volume(cur, step, increase);
    state.apply_volume(next, false);
    state.inner().schedule_persist_config();
    let patch = state.player_state.lock().controls_patch();
    let _ = app.emit("volume:hud", next);
    let _ = app.emit("player:controls", patch.clone());
    patch
}

#[tauri::command]
pub fn undo_sponsor_skip(state: State<'_, SharedAppState>, uuid: String, from_secs: f64) {
    if let Some((clean_uuid, clean_secs)) = sanitize_undo_sponsor_skip(uuid, from_secs) {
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

#[tauri::command]
pub async fn switch_audio_quality(
    app: AppHandle,
    state: State<'_, SharedAppState>,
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
                    state.inner(),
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
                    spawn_background_cache_download(
                        state.inner(),
                        track.video_id.clone(),
                        chosen,
                        q_cfg,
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

#[tauri::command]
pub fn set_repeat_shuffle(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    repeat_mode: Option<String>,
    shuffle: Option<bool>,
) -> PlayerStateSnapshot {
    {
        let mut ps = state.player_state.lock();
        apply_repeat_shuffle_state(&mut ps, repeat_mode, shuffle);
    }
    let snap = state.player_state.lock().clone();
    state.persist_session_async();
    let _ = app.emit("player:state", snap.clone());
    snap
}

#[cfg(test)]
mod tests {
    use super::{
        NextQueueAction, PreparedNextAction, PreparedPreviousAction, apply_clear_upcoming_queue,
        apply_enqueue_track, apply_pause_state, apply_play_track_state, apply_remove_from_queue,
        apply_reorder_queue, apply_repeat_shuffle_state, apply_seek_state, apply_stop_state,
        apply_toggle_play_pause_state, prepare_advance_next_state, prepare_advance_previous_state,
        resolve_exact_cache_hit_payload, sanitize_undo_sponsor_skip, select_next_queue_index,
        select_prev_queue_index, should_rewind_instead_of_previous,
    };
    use crate::config::{CodecPreference, QualityPreference};
    use crate::models::{
        AudioStreamInfo, PlayerStateSnapshot, ResolvedAudioStream, SponsorSegment, TrackItem,
    };
    use crate::state::{PlaybackGeneration, PrefetchedTrack};
    use std::time::Instant;

    fn make_track(id: &str, duration_secs: u32) -> TrackItem {
        TrackItem {
            video_id: id.into(),
            title: format!("Title {id}"),
            artist: "Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs,
            thumbnail_url: String::new(),
        }
    }

    #[test]
    fn play_track_state_clamps_queue_index_handles_empty_queue_and_clears_transient_fields() {
        let track_a = make_track("dQw4w9WgXcQ", 213);
        let track_b = make_track("9bZkp7q19f0", 252);
        let mut ps = PlayerStateSnapshot {
            position_secs: 42.5,
            error_message: Some("previous stream error".into()),
            sponsor_segments: vec![SponsorSegment {
                uuid: "seg-1".into(),
                category: "sponsor".into(),
                start: 10.0,
                end: 20.0,
            }],
            ..Default::default()
        };

        // Out-of-bounds queue_index clamps to last queue element and transient fields reset.
        apply_play_track_state(
            &mut ps,
            &track_b,
            Some(vec![track_a.clone(), track_b.clone()]),
            Some(99),
        );
        assert_eq!(
            ps.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("9bZkp7q19f0")
        );
        assert!(ps.is_buffering);
        assert!(ps.is_playing);
        assert_eq!(ps.position_secs, 0.0);
        assert_eq!(ps.duration_secs, 252.0);
        assert!(ps.error_message.is_none());
        assert!(ps.sponsor_segments.is_empty());
        assert_eq!(ps.queue.len(), 2);
        assert_eq!(ps.queue_index, 1);

        // Explicit empty queue falls back to a single-track queue containing the played track.
        apply_play_track_state(&mut ps, &track_a, Some(Vec::new()), Some(5));
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "dQw4w9WgXcQ");
        assert_eq!(ps.queue_index, 0);

        // Omitting queue when existing queue is non-empty preserves existing queue and queue_index.
        ps.queue = vec![track_a.clone(), track_b.clone()];
        ps.queue_index = 1;
        apply_play_track_state(&mut ps, &track_a, None, None);
        assert_eq!(ps.queue.len(), 2);
        assert_eq!(ps.queue_index, 1);

        // Omitting queue when existing queue is empty initializes a single-track queue.
        ps.queue.clear();
        apply_play_track_state(&mut ps, &track_b, None, None);
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "9bZkp7q19f0");
        assert_eq!(ps.queue_index, 0);
    }

    #[test]
    fn toggle_play_pause_state_handles_idle_normal_and_cold_resume_transitions() {
        let mut idle = PlayerStateSnapshot::default();
        assert!(apply_toggle_play_pause_state(&mut idle, true).is_none());
        assert!(!idle.is_playing);
        assert!(!idle.is_buffering);

        let track = make_track("dQw4w9WgXcQ", 213);
        let mut ps = PlayerStateSnapshot {
            current_track: Some(track),
            is_playing: false,
            is_buffering: false,
            position_secs: 35.0,
            duration_secs: 213.0,
            error_message: Some("stale error".into()),
            ..Default::default()
        };

        // Cold resume: paused -> playing with empty stream sets buffering and clears stale error.
        let cold = apply_toggle_play_pause_state(&mut ps, true).expect("active track transition");
        assert!(cold.next_playing);
        assert!(!cold.cancelled_buffering);
        assert_eq!(cold.track.video_id, "dQw4w9WgXcQ");
        assert_eq!(cold.position_secs, 35.0);
        assert_eq!(cold.duration_secs, 213.0);
        assert!(ps.is_playing);
        assert!(ps.is_buffering);
        assert!(ps.error_message.is_none());

        // Pausing while buffering clears is_buffering and signals cancellation.
        let paused_while_buffering =
            apply_toggle_play_pause_state(&mut ps, true).expect("pause while buffering transition");
        assert!(!paused_while_buffering.next_playing);
        assert!(paused_while_buffering.cancelled_buffering);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // Normal resume (stream already loaded): paused -> playing keeps buffering false.
        let warm = apply_toggle_play_pause_state(&mut ps, false).expect("warm resume transition");
        assert!(warm.next_playing);
        assert!(!warm.cancelled_buffering);
        assert!(ps.is_playing);
        assert!(!ps.is_buffering);

        // Normal pause: playing -> paused does not trigger cold-load buffering or cancellation.
        let normal_pause = apply_toggle_play_pause_state(&mut ps, false).expect("pause transition");
        assert!(!normal_pause.next_playing);
        assert!(!normal_pause.cancelled_buffering);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // apply_pause_state clears is_playing/is_buffering and reports cancelled buffering accurately.
        ps.is_playing = true;
        ps.is_buffering = false;
        assert!(!apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        ps.is_playing = true;
        ps.is_buffering = true;
        assert!(apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);

        // apply_stop_state clears is_playing, is_buffering, and resets position_secs to 0.0.
        ps.is_playing = true;
        ps.is_buffering = true;
        ps.position_secs = 92.5;
        apply_stop_state(&mut ps);
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
        assert_eq!(ps.position_secs, 0.0);
    }

    #[test]
    fn seek_state_clamps_negative_and_non_finite_positions() {
        let track = make_track("dQw4w9WgXcQ", 200);
        let mut ps = PlayerStateSnapshot {
            current_track: Some(track),
            is_playing: true,
            position_secs: 50.0,
            duration_secs: 200.0,
            ..Default::default()
        };

        let (clamped, playing, track_opt, dur) = apply_seek_state(&mut ps, 75.25);
        assert_eq!(clamped, 75.25);
        assert_eq!(ps.position_secs, 75.25);
        assert!(playing);
        assert_eq!(
            track_opt.as_ref().map(|t| t.video_id.as_str()),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(dur, 200.0);

        let (neg, _, _, _) = apply_seek_state(&mut ps, -12.5);
        assert_eq!(neg, 0.0);
        assert_eq!(ps.position_secs, 0.0);

        let (nan, _, _, _) = apply_seek_state(&mut ps, f64::NAN);
        assert_eq!(nan, 0.0);
        assert_eq!(ps.position_secs, 0.0);

        let (inf, _, _, _) = apply_seek_state(&mut ps, f64::INFINITY);
        assert_eq!(inf, 0.0);
        assert_eq!(ps.position_secs, 0.0);

        let (neg_inf, _, _, _) = apply_seek_state(&mut ps, f64::NEG_INFINITY);
        assert_eq!(neg_inf, 0.0);
        assert_eq!(ps.position_secs, 0.0);
    }

    #[test]
    fn repeat_shuffle_state_updates_only_specified_fields() {
        let mut ps = PlayerStateSnapshot {
            repeat_mode: "off".into(),
            shuffle: false,
            ..Default::default()
        };

        apply_repeat_shuffle_state(&mut ps, Some("one".into()), None);
        assert_eq!(ps.repeat_mode, "one");
        assert!(!ps.shuffle);

        apply_repeat_shuffle_state(&mut ps, None, Some(true));
        assert_eq!(ps.repeat_mode, "one");
        assert!(ps.shuffle);

        apply_repeat_shuffle_state(&mut ps, Some("all".into()), Some(false));
        assert_eq!(ps.repeat_mode, "all");
        assert!(!ps.shuffle);

        apply_repeat_shuffle_state(&mut ps, None, None);
        assert_eq!(ps.repeat_mode, "all");
        assert!(!ps.shuffle);
    }

    #[test]
    fn enqueue_track_play_next_inserts_after_active_and_append_adds_to_end() {
        let track_a = make_track("aaaaaaaaaaa", 180);
        let track_b = make_track("bbbbbbbbbbb", 200);
        let track_c = make_track("ccccccccccc", 210);
        let track_d = make_track("ddddddddddd", 220);

        // Empty queue initializes queue_index = 0
        let mut ps = PlayerStateSnapshot::default();
        apply_enqueue_track(&mut ps, track_a.clone(), true);
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "aaaaaaaaaaa");
        assert_eq!(ps.queue_index, 0);

        // Append adds to end
        apply_enqueue_track(&mut ps, track_b.clone(), false);
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaa", "bbbbbbbbbbb"]
        );

        // Play next inserts immediately after active track (index 0 -> index 1)
        apply_enqueue_track(&mut ps, track_c.clone(), true);
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaa", "ccccccccccc", "bbbbbbbbbbb"]
        );
        assert_eq!(ps.queue_index, 0);

        // When queue_index is at the end, play_next clamps and appends cleanly
        ps.queue_index = 2;
        apply_enqueue_track(&mut ps, track_d.clone(), true);
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaa", "ccccccccccc", "bbbbbbbbbbb", "ddddddddddd"]
        );
        assert_eq!(ps.queue_index, 2);
    }

    #[test]
    fn remove_from_queue_preserves_active_track_and_adjusts_queue_index() {
        let t0 = make_track("00000000000", 180);
        let t1 = make_track("11111111111", 180);
        let t2 = make_track("22222222222", 180);
        let t3 = make_track("33333333333", 180);
        let mut ps = PlayerStateSnapshot {
            queue: vec![t0, t1, t2, t3],
            queue_index: 1,
            ..Default::default()
        };

        // Out-of-bounds and active item cannot be removed
        assert!(!apply_remove_from_queue(&mut ps, 4));
        assert!(!apply_remove_from_queue(&mut ps, 1));
        assert_eq!(ps.queue.len(), 4);
        assert_eq!(ps.queue_index, 1);

        // Removing an upcoming track preserves queue_index
        assert!(apply_remove_from_queue(&mut ps, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["00000000000", "11111111111", "33333333333"]
        );
        assert_eq!(ps.queue_index, 1);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Removing a past track decrements queue_index to keep active item intact
        assert!(apply_remove_from_queue(&mut ps, 0));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["11111111111", "33333333333"]
        );
        assert_eq!(ps.queue_index, 0);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");
    }

    #[test]
    fn reorder_queue_moves_items_and_tracks_active_index_across_directions() {
        let t0 = make_track("00000000000", 180);
        let t1 = make_track("11111111111", 180);
        let t2 = make_track("22222222222", 180);
        let t3 = make_track("33333333333", 180);
        let mut ps = PlayerStateSnapshot {
            queue: vec![t0, t1, t2, t3],
            queue_index: 1,
            ..Default::default()
        };

        // Invalid and no-op moves return false
        assert!(!apply_reorder_queue(&mut ps, 1, 1));
        assert!(!apply_reorder_queue(&mut ps, 4, 0));
        assert!(!apply_reorder_queue(&mut ps, 0, 4));

        // Reorder purely within upcoming tracks (2 <-> 3) keeps queue_index unchanged
        assert!(apply_reorder_queue(&mut ps, 3, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["00000000000", "11111111111", "33333333333", "22222222222"]
        );
        assert_eq!(ps.queue_index, 1);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Move item from before active to after active (0 -> 2): active shifts left (1 -> 0)
        assert!(apply_reorder_queue(&mut ps, 0, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["11111111111", "33333333333", "00000000000", "22222222222"]
        );
        assert_eq!(ps.queue_index, 0);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Move active item itself (0 -> 2): queue_index follows to 2
        assert!(apply_reorder_queue(&mut ps, 0, 2));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["33333333333", "00000000000", "11111111111", "22222222222"]
        );
        assert_eq!(ps.queue_index, 2);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");

        // Move item from after active to before active (3 -> 1): active shifts right (2 -> 3)
        assert!(apply_reorder_queue(&mut ps, 3, 1));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["33333333333", "22222222222", "00000000000", "11111111111"]
        );
        assert_eq!(ps.queue_index, 3);
        assert_eq!(ps.queue[ps.queue_index].video_id, "11111111111");
    }

    #[test]
    fn clear_upcoming_queue_keeps_current_and_past_tracks_only() {
        let mut empty = PlayerStateSnapshot::default();
        assert!(!apply_clear_upcoming_queue(&mut empty));

        let t0 = make_track("00000000000", 180);
        let t1 = make_track("11111111111", 180);
        let t2 = make_track("22222222222", 180);
        let t3 = make_track("33333333333", 180);
        let mut ps = PlayerStateSnapshot {
            queue: vec![t0, t1, t2, t3],
            queue_index: 1,
            ..Default::default()
        };

        assert!(apply_clear_upcoming_queue(&mut ps));
        assert_eq!(
            ps.queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["00000000000", "11111111111"]
        );
        assert_eq!(ps.queue_index, 1);

        // Second call is a no-op because no upcoming items remain
        assert!(!apply_clear_upcoming_queue(&mut ps));
        assert_eq!(ps.queue.len(), 2);
    }

    #[test]
    fn select_next_queue_index_handles_sequential_repeat_shuffle_and_radio_expansion() {
        // Empty queue always stops
        assert_eq!(
            select_next_queue_index(0, 0, false, "all", true, 42),
            NextQueueAction::Stop
        );

        // Sequential progression
        assert_eq!(
            select_next_queue_index(3, 0, false, "off", false, 0),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(3, 1, false, "off", false, 0),
            NextQueueAction::PlayIndex(2)
        );

        // End of queue: repeat off + radio off -> Stop
        assert_eq!(
            select_next_queue_index(3, 2, false, "off", false, 0),
            NextQueueAction::Stop
        );

        // End of queue: repeat off + radio on -> ExpandRadio
        assert_eq!(
            select_next_queue_index(3, 2, false, "off", true, 0),
            NextQueueAction::ExpandRadio
        );

        // End of queue: repeat all wraps to 0 (even if radio is enabled)
        assert_eq!(
            select_next_queue_index(3, 2, false, "all", true, 0),
            NextQueueAction::PlayIndex(0)
        );

        // Manual next while repeat_mode == "one" still advances sequentially and stops/expands at end
        assert_eq!(
            select_next_queue_index(3, 0, false, "one", false, 0),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(3, 2, false, "one", false, 0),
            NextQueueAction::Stop
        );

        // Shuffle with 2 tracks never picks current index even when rng_seed % len == current
        assert_eq!(
            select_next_queue_index(2, 0, true, "off", false, 0),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(2, 0, true, "off", false, 1),
            NextQueueAction::PlayIndex(1)
        );
        assert_eq!(
            select_next_queue_index(2, 1, true, "off", false, 1),
            NextQueueAction::PlayIndex(0)
        );
        assert_eq!(
            select_next_queue_index(2, 1, true, "off", false, 2),
            NextQueueAction::PlayIndex(0)
        );

        // Shuffle with 5 tracks always picks a valid index != current
        for cur in 0..5 {
            for seed in 0..15u64 {
                match select_next_queue_index(5, cur, true, "off", false, seed) {
                    NextQueueAction::PlayIndex(idx) => {
                        assert!(idx < 5);
                        assert_ne!(idx, cur);
                    }
                    other => panic!("expected PlayIndex for shuffle, got {other:?}"),
                }
            }
        }

        // Shuffle with single-item queue falls back to repeat/radio/stop
        assert_eq!(
            select_next_queue_index(1, 0, true, "all", false, 0),
            NextQueueAction::PlayIndex(0)
        );
        assert_eq!(
            select_next_queue_index(1, 0, true, "off", true, 0),
            NextQueueAction::ExpandRadio
        );
        assert_eq!(
            select_next_queue_index(1, 0, true, "off", false, 0),
            NextQueueAction::Stop
        );
    }

    #[test]
    fn select_prev_queue_index_steps_back_wraps_on_repeat_all_and_clamps_at_zero() {
        assert_eq!(select_prev_queue_index(0, 0, "off"), None);
        assert_eq!(select_prev_queue_index(0, 0, "all"), None);

        assert_eq!(select_prev_queue_index(3, 2, "off"), Some(1));
        assert_eq!(select_prev_queue_index(3, 1, "off"), Some(0));
        assert_eq!(select_prev_queue_index(3, 0, "off"), Some(0));
        assert_eq!(select_prev_queue_index(3, 0, "one"), Some(0));
        assert_eq!(select_prev_queue_index(3, 0, "all"), Some(2));

        // Out-of-bounds queue_index clamps safely before stepping back
        assert_eq!(select_prev_queue_index(3, 99, "off"), Some(1));
        assert_eq!(select_prev_queue_index(1, 0, "all"), Some(0));
    }

    #[test]
    fn rapid_next_preparation_advances_monotonically_without_duplicate_indices() {
        let queue = vec![
            make_track("00000000000", 180),
            make_track("11111111111", 190),
            make_track("22222222222", 200),
            make_track("33333333333", 210),
        ];
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[0].clone()),
            queue,
            queue_index: 0,
            is_playing: true,
            is_buffering: false,
            position_secs: 45.0,
            repeat_mode: "off".into(),
            ..Default::default()
        };
        let playback_generation = PlaybackGeneration::new();

        let mut seen_indices = Vec::new();
        let mut prev_gen = playback_generation.current();

        // Rapidly press Next 3 times -> 0 -> 1 -> 2 -> 3 with strictly increasing generation
        for expected_idx in 1..=3usize {
            match prepare_advance_next_state(&mut ps, &playback_generation, false, true, true, 0) {
                PreparedNextAction::PlayPrepared {
                    track,
                    generation,
                    snap,
                } => {
                    assert!(generation > prev_gen);
                    prev_gen = generation;
                    assert_eq!(snap.queue_index, expected_idx);
                    assert_eq!(ps.queue_index, expected_idx);
                    assert_eq!(track.video_id, format!("{expected_idx}").repeat(11));
                    assert!(snap.is_buffering);
                    assert!(snap.is_playing);
                    assert_eq!(snap.position_secs, 0.0);
                    assert_eq!(snap.queue.len(), 4);
                    seen_indices.push(snap.queue_index);
                }
                _ => panic!("expected PlayPrepared for index {expected_idx}"),
            }
        }
        assert_eq!(seen_indices, vec![1, 2, 3]);

        // Next at end of queue with auto_discover=true bumps generation and enters ExpandRadio
        match prepare_advance_next_state(&mut ps, &playback_generation, false, true, true, 0) {
            PreparedNextAction::ExpandRadio { generation, snap } => {
                assert!(generation > prev_gen);
                assert!(snap.is_buffering);
                assert!(snap.is_playing);
                assert_eq!(snap.position_secs, 0.0);
                assert_eq!(snap.queue_index, 3);
            }
            _ => panic!("expected ExpandRadio at end of queue"),
        }
    }

    #[test]
    fn previous_track_only_rewinds_when_not_buffering_and_past_threshold() {
        // Never rewind while buffering, even if position_secs > 3.5
        assert!(!should_rewind_instead_of_previous(true, 10.0));
        assert!(!should_rewind_instead_of_previous(true, 3.6));
        assert!(!should_rewind_instead_of_previous(true, 0.0));

        // When not buffering, rewind strictly past 3.5s
        assert!(!should_rewind_instead_of_previous(false, 0.0));
        assert!(!should_rewind_instead_of_previous(false, 3.5));
        assert!(should_rewind_instead_of_previous(false, 3.51));
        assert!(should_rewind_instead_of_previous(false, 42.0));

        let queue = vec![
            make_track("00000000000", 180),
            make_track("11111111111", 190),
            make_track("22222222222", 200),
        ];
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[2].clone()),
            queue,
            queue_index: 2,
            is_playing: true,
            is_buffering: true,
            position_secs: 18.0, // stale high position while buffering
            repeat_mode: "off".into(),
            ..Default::default()
        };
        let playback_generation = PlaybackGeneration::new();

        // While buffering with position_secs > 3.5 -> steps back to index 1 instead of rewinding
        let gen1 = match prepare_advance_previous_state(&mut ps, &playback_generation) {
            PreparedPreviousAction::PlayPrepared {
                track,
                generation,
                snap,
            } => {
                assert_eq!(track.video_id, "11111111111");
                assert_eq!(snap.queue_index, 1);
                assert_eq!(ps.queue_index, 1);
                assert_eq!(snap.position_secs, 0.0);
                assert!(snap.is_buffering);
                generation
            }
            _ => panic!("expected PlayPrepared when buffering"),
        };

        // Once settled (!is_buffering) and past 3.5s -> rewinds to 0.0 without bumping generation
        ps.is_buffering = false;
        ps.position_secs = 12.0;
        match prepare_advance_previous_state(&mut ps, &playback_generation) {
            PreparedPreviousAction::RewindToStart { clamped, snap, .. } => {
                assert_eq!(clamped, 0.0);
                assert_eq!(snap.position_secs, 0.0);
                assert_eq!(snap.queue_index, 1);
                assert_eq!(playback_generation.current(), gen1);
            }
            _ => panic!("expected RewindToStart when settled past 3.5s"),
        }

        // Pressing Previous again at 0.0s -> steps back to index 0 and bumps generation
        match prepare_advance_previous_state(&mut ps, &playback_generation) {
            PreparedPreviousAction::PlayPrepared {
                track,
                generation,
                snap,
            } => {
                assert!(generation > gen1);
                assert_eq!(track.video_id, "00000000000");
                assert_eq!(snap.queue_index, 0);
            }
            _ => panic!("expected PlayPrepared at 0.0s"),
        }
    }

    #[test]
    fn repeat_mode_and_undo_sponsor_skip_reject_invalid_inputs() {
        let mut ps = PlayerStateSnapshot {
            repeat_mode: "all".into(),
            ..Default::default()
        };
        apply_repeat_shuffle_state(&mut ps, Some("  ONE ".into()), None);
        assert_eq!(ps.repeat_mode, "one");

        // Invalid repeat_mode strings are ignored without clobbering existing mode
        apply_repeat_shuffle_state(&mut ps, Some("infinite".into()), None);
        assert_eq!(ps.repeat_mode, "one");
        apply_repeat_shuffle_state(&mut ps, Some(String::new()), None);
        assert_eq!(ps.repeat_mode, "one");

        assert_eq!(
            sanitize_undo_sponsor_skip("  seg-123 ".into(), 12.5),
            Some(("seg-123".into(), 12.5))
        );
        assert!(sanitize_undo_sponsor_skip(String::new(), 12.5).is_none());
        assert!(sanitize_undo_sponsor_skip("x".repeat(129), 12.5).is_none());
        assert!(sanitize_undo_sponsor_skip("seg-1".into(), -0.1).is_none());
        assert!(sanitize_undo_sponsor_skip("seg-1".into(), f64::NAN).is_none());
        assert!(sanitize_undo_sponsor_skip("seg-1".into(), f64::INFINITY).is_none());
    }

    #[test]
    fn exact_cache_hit_reuses_prefetched_sponsorblock_segments_and_available_streams() {
        let cached_info = AudioStreamInfo {
            itag: 251,
            codec: "OPUS".into(),
            bitrate_kbps: 160,
            sample_rate: 48_000,
            quality_label: "OPUS • 160 kbps".into(),
            source: "cache".into(),
        };
        let cached_stream = ResolvedAudioStream {
            info: cached_info.clone(),
            url: String::new(),
            content_length: 1024,
            mime_type: "audio/webm".into(),
            user_agent: None,
            duration_secs: 180.0,
            loudness_db: None,
        };

        // 1. No prefetch available -> single cached stream, empty segments, sponsorblock_resolved == false
        let (avail_none, segs_none, sb_none) =
            resolve_exact_cache_hit_payload(&cached_stream, None);
        assert_eq!(avail_none.len(), 1);
        assert_eq!(avail_none[0].itag, 251);
        assert_eq!(avail_none[0].source, "cache");
        assert!(segs_none.is_empty());
        assert!(!sb_none);

        // 2. Prefetched track with SponsorBlock segments and multiple available streams
        let expected_segments = vec![SponsorSegment {
            uuid: "seg-intro".into(),
            category: "intro".into(),
            start: 0.0,
            end: 8.5,
        }];
        let alt_stream_info = AudioStreamInfo {
            itag: 140,
            codec: "AAC".into(),
            bitrate_kbps: 128,
            sample_rate: 44_100,
            quality_label: "AAC • 128 kbps".into(),
            source: "innertube".into(),
        };
        let live_primary_info = AudioStreamInfo {
            source: "innertube".into(),
            ..cached_info
        };
        let prefetched_full = PrefetchedTrack {
            video_id: "dQw4w9WgXcQ".into(),
            quality_pref: QualityPreference::Auto,
            codec_pref: CodecPreference::Auto,
            chosen: cached_stream.clone(),
            available: vec![live_primary_info, alt_stream_info],
            segments: expected_segments.clone(),
            fetched_at: Instant::now(),
        };
        let (avail_full, segs_full, sb_full) =
            resolve_exact_cache_hit_payload(&cached_stream, Some(prefetched_full));
        assert_eq!(avail_full.len(), 2);
        assert_eq!(avail_full[0].itag, 251);
        assert_eq!(avail_full[0].source, "innertube");
        assert_eq!(avail_full[1].itag, 140);
        assert_eq!(avail_full[1].codec, "AAC");
        assert_eq!(segs_full, expected_segments);
        assert!(sb_full);

        // 3. Prefetched track with empty segments & empty available -> falls back to cached info,
        //    but marks sponsorblock_resolved == true so we don't redundantly re-fetch.
        let prefetched_empty = PrefetchedTrack {
            video_id: "dQw4w9WgXcQ".into(),
            quality_pref: QualityPreference::Auto,
            codec_pref: CodecPreference::Auto,
            chosen: cached_stream.clone(),
            available: Vec::new(),
            segments: Vec::new(),
            fetched_at: Instant::now(),
        };
        let (avail_empty, segs_empty, sb_empty) =
            resolve_exact_cache_hit_payload(&cached_stream, Some(prefetched_empty));
        assert_eq!(avail_empty.len(), 1);
        assert_eq!(avail_empty[0].itag, 251);
        assert_eq!(avail_empty[0].source, "cache");
        assert!(segs_empty.is_empty());
        assert!(sb_empty);
    }

    #[test]
    fn advance_playback_next_aborts_state_preparation_on_expected_generation_mismatch() {
        let queue = vec![
            make_track("00000000000", 180),
            make_track("11111111111", 190),
        ];
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[0].clone()),
            queue,
            queue_index: 0,
            is_playing: false,
            is_buffering: false,
            repeat_mode: "off".into(),
            ..Default::default()
        };
        let playback_generation = PlaybackGeneration::new();
        let stale_gen = playback_generation.next();
        let current_gen = playback_generation.next();

        // Stale TrackEnded generation must abort without advancing queue_index or mutating state.
        assert!(
            super::prepare_advance_next_if_current(
                &mut ps,
                &playback_generation,
                true,
                true,
                false,
                0,
                Some(stale_gen),
            )
            .is_none()
        );
        assert_eq!(ps.queue_index, 0);
        assert_eq!(
            ps.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("00000000000")
        );
        assert_eq!(playback_generation.current(), current_gen);

        // Current generation proceeds and advances queue_index to 1.
        let prepared = super::prepare_advance_next_if_current(
            &mut ps,
            &playback_generation,
            true,
            true,
            false,
            0,
            Some(current_gen),
        );
        assert!(matches!(
            prepared,
            Some(PreparedNextAction::PlayPrepared { .. })
        ));
        assert_eq!(ps.queue_index, 1);

        // Manual Next (`expected_generation == None`) works regardless of prior generation.
        ps.queue_index = 0;
        let manual = super::prepare_advance_next_if_current(
            &mut ps,
            &playback_generation,
            false,
            true,
            false,
            0,
            None,
        );
        assert!(matches!(
            manual,
            Some(PreparedNextAction::PlayPrepared { .. })
        ));
        assert_eq!(ps.queue_index, 1);
    }

    #[test]
    fn merge_radio_tracks_detects_interior_queue_mutation_with_same_len_and_endpoints() {
        let t_first = make_track("first000000", 180);
        let t_mid_old = make_track("midold00000", 180);
        let t_mid_new = make_track("midnew00000", 180);
        let t_last = make_track("last0000000", 180);
        let t_fresh = make_track("fresh000000", 180);

        let snapshot = vec![t_first.clone(), t_mid_old, t_last.clone()];
        // Mutate only the middle element while keeping len(), first(), and last() identical.
        let mut live_queue = vec![t_first, t_mid_new.clone(), t_last];
        let surviving = vec![t_mid_new, t_fresh];

        let added = super::merge_radio_tracks_into_queue(&mut live_queue, &snapshot, surviving);
        assert_eq!(added, 1);
        assert_eq!(
            live_queue
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            vec!["first000000", "midnew00000", "last0000000", "fresh000000"]
        );
    }

    #[test]
    fn enrich_track_and_clamp_restored_start_preserve_load_resolved_track_invariants() {
        let zero_dur_track = make_track("dQw4w9WgXcQ", 0);
        let (enriched, resolved_dur) = super::enrich_track_and_duration(&zero_dur_track, 212.6);
        assert_eq!(enriched.duration_secs, 213);
        assert!((resolved_dur - 212.6).abs() < 0.001);

        let known_dur_track = make_track("9bZkp7q19f0", 180);
        let (unchanged, fallback_dur) = super::enrich_track_and_duration(&known_dur_track, 0.5);
        assert_eq!(unchanged.duration_secs, 180);
        assert_eq!(fallback_dur, 180.0);

        // Near-EOF restored timestamps reset to 0.0; mid-track and non-finite positions clamp safely.
        assert_eq!(super::clamp_restored_start_secs(-5.0, 200.0), 0.0);
        assert_eq!(super::clamp_restored_start_secs(f64::NAN, 200.0), 0.0);
        assert_eq!(super::clamp_restored_start_secs(42.5, 200.0), 42.5);
        assert_eq!(super::clamp_restored_start_secs(198.0, 200.0), 0.0);
        assert_eq!(super::clamp_restored_start_secs(197.9, 200.0), 197.9);
    }

    #[test]
    fn stop_and_pause_transitions_with_has_loaded_stream_allow_clean_cold_reload() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let has_loaded_stream = AtomicBool::new(true);
        let mut ps = PlayerStateSnapshot {
            current_track: Some(make_track("dQw4w9WgXcQ", 213)),
            is_playing: true,
            is_buffering: true,
            position_secs: 64.5,
            duration_secs: 213.0,
            ..Default::default()
        };

        // Stop clears has_loaded_stream, playing, buffering, and resets position to 0.0.
        has_loaded_stream.store(false, Ordering::Release);
        apply_stop_state(&mut ps);
        assert!(!has_loaded_stream.load(Ordering::Acquire));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
        assert_eq!(ps.position_secs, 0.0);

        // Next toggle when !has_loaded_stream triggers cold load.
        let needs_cold_load = !has_loaded_stream.load(Ordering::Acquire);
        let cold = apply_toggle_play_pause_state(&mut ps, needs_cold_load)
            .expect("cold reload after stop should transition");
        assert!(cold.next_playing);
        assert!(!cold.cancelled_buffering);
        assert!(ps.is_playing);
        assert!(ps.is_buffering);

        // Pause while buffering cancels buffering without marking stream loaded.
        assert!(apply_pause_state(&mut ps));
        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
        assert!(!has_loaded_stream.load(Ordering::Acquire));
    }
}
