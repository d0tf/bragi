use crate::audio::engine::AudioCommand;
use crate::config::{DoNotTrackConfig, QualityChangerConfig, SponsorBlockConfig};
use crate::models::{AudioStreamInfo, ResolvedAudioStream, SponsorSegment};
use crate::plugins::sponsorblock;
use crate::state::{
    SharedAppState, SponsorBlockRefreshGuard, should_apply_sponsorblock_segments,
    sponsorblock_config_matches,
};
use crate::ytm;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter};

pub(super) fn resolve_exact_cache_hit_payload(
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

pub(super) fn spawn_background_cache_download(
    state: &SharedAppState,
    video_id: String,
    stream: ResolvedAudioStream,
    quality_cfg: QualityChangerConfig,
) {
    spawn_background_cache_download_delayed(state, video_id, stream, quality_cfg, None);
}

pub(super) fn spawn_background_cache_download_delayed(
    state: &SharedAppState,
    video_id: String,
    stream: ResolvedAudioStream,
    quality_cfg: QualityChangerConfig,
    delay: Option<(std::time::Duration, u64)>,
) {
    if stream.url.is_empty() {
        return;
    }
    let Some(guard) = state.audio_cache.try_begin_download(&video_id) else {
        return;
    };
    let st = state.clone();
    let cache = state.audio_cache.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        if let Some((wait_dur, expected_generation)) = delay {
            tokio::time::sleep(wait_dur).await;
            if !st.is_playback_generation_current(expected_generation) {
                return;
            }
        }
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

pub(super) fn spawn_opportunistic_sponsorblock(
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
