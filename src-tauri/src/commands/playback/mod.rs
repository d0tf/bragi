mod orchestrator;
mod prefetch;
mod queue;

use crate::config::QualityPreference;
use crate::models::{PlayerControlsPatch, PlayerStateSnapshot, TrackItem};
use crate::state::SharedAppState;
use tauri::{AppHandle, State};

pub use orchestrator::{
    StreamRecoveryRequest, advance_playback_next, advance_playback_previous,
    recover_interrupted_stream, resume_restored_track,
};
pub(crate) use orchestrator::{
    pause_internal, play_internal, play_track_internal, seek_delta_internal,
    seek_to_clamped_internal, seek_to_internal, stop_internal, toggle_play_pause_internal,
};
pub(crate) use prefetch::maybe_spawn_next_track_prefetch;
#[cfg(test)]
use queue::{
    NextQueueAction, PreparedNextAction, PreparedPreviousAction, apply_clear_upcoming_queue,
    apply_enqueue_track, apply_remove_from_queue, apply_reorder_queue,
    merge_radio_tracks_into_queue, prepare_advance_next_if_current, prepare_advance_next_state,
    prepare_advance_previous_state, select_next_queue_index, select_prev_queue_index,
    should_rewind_instead_of_previous,
};

#[cfg(test)]
use orchestrator::{clamp_restored_start_secs, enrich_track_and_duration};
#[cfg(test)]
use prefetch::resolve_exact_cache_hit_payload;

// --- Pure Playback State Transitions & Commands ---

pub(super) fn apply_play_track_state(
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

#[tauri::command]
pub fn get_player_state(state: State<'_, SharedAppState>) -> PlayerStateSnapshot {
    state.player_state.lock().clone()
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

/// Manually or automatically discover & append fresh YouTube Music Radio tracks to Up Next.
#[tauri::command]
pub async fn load_more_radio(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<PlayerStateSnapshot, String> {
    queue::load_more_radio_internal(app, state.inner().clone()).await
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
    queue::enqueue_track_internal(&app, state.inner(), track, play_next)
}

#[tauri::command]
pub fn remove_from_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    index: usize,
) -> PlayerStateSnapshot {
    queue::remove_from_queue_internal(&app, state.inner(), index)
}

#[tauri::command]
pub fn reorder_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    from_index: usize,
    to_index: usize,
) -> PlayerStateSnapshot {
    queue::reorder_queue_internal(&app, state.inner(), from_index, to_index)
}

#[tauri::command]
pub fn clear_upcoming_queue(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> PlayerStateSnapshot {
    queue::clear_upcoming_queue_internal(&app, state.inner())
}

/// Like or unlike a track directly on YouTube Music (`WEB_REMIX`).
#[tauri::command]
pub async fn set_track_like(
    state: State<'_, SharedAppState>,
    video_id: String,
    liked: bool,
) -> Result<bool, String> {
    orchestrator::set_track_like_internal(state.inner(), video_id, liked).await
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
    orchestrator::set_volume_internal(&app, state.inner(), volume_percent, muted)
}

#[tauri::command]
pub fn step_precise_volume(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    increase: bool,
) -> PlayerControlsPatch {
    orchestrator::step_precise_volume_internal(&app, state.inner(), increase)
}

#[tauri::command]
pub fn undo_sponsor_skip(state: State<'_, SharedAppState>, uuid: String, from_secs: f64) {
    orchestrator::undo_sponsor_skip_internal(state.inner(), uuid, from_secs);
}

#[tauri::command]
pub async fn switch_audio_quality(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    preference: QualityPreference,
) -> Result<PlayerStateSnapshot, String> {
    orchestrator::switch_audio_quality_internal(&app, state.inner(), preference).await
}

#[tauri::command]
pub fn set_repeat_shuffle(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    repeat_mode: Option<String>,
    shuffle: Option<bool>,
) -> PlayerStateSnapshot {
    orchestrator::set_repeat_shuffle_internal(&app, state.inner(), repeat_mode, shuffle)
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
