use super::apply_play_track_state;
use crate::models::{PlayerStateSnapshot, TrackItem};
use crate::state::SharedAppState;
use crate::ytm;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter};

pub(super) fn apply_enqueue_track(ps: &mut PlayerStateSnapshot, track: TrackItem, play_next: bool) {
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

pub(super) fn apply_remove_from_queue(ps: &mut PlayerStateSnapshot, index: usize) -> bool {
    if index >= ps.queue.len() || index == ps.queue_index {
        return false;
    }
    ps.queue.remove(index);
    if index < ps.queue_index {
        ps.queue_index -= 1;
    }
    true
}

pub(super) fn apply_reorder_queue(
    ps: &mut PlayerStateSnapshot,
    from_index: usize,
    to_index: usize,
) -> bool {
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

pub(super) fn apply_clear_upcoming_queue(ps: &mut PlayerStateSnapshot) -> bool {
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

pub(super) fn merge_radio_tracks_into_queue(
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

pub(super) fn merge_radio_candidates_and_snapshot(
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextQueueAction {
    PlayIndex(usize),
    ExpandRadio,
    Stop,
}

static SHUFFLE_SEED_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_shuffle_seed() -> u64 {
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

pub(super) enum PreparedNextAction {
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

pub(super) fn prepare_advance_next_state(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
    from_ended: bool,
    has_loaded_stream: bool,
    auto_discover: bool,
    rng_seed: u64,
) -> PreparedNextAction {
    if from_ended
        && ps.repeat_mode == "one"
        && let Some(track) = ps.current_track.clone()
    {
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

pub(super) enum PreparedPreviousAction {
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

pub(super) fn prepare_advance_previous_state(
    ps: &mut PlayerStateSnapshot,
    playback_generation: &crate::state::PlaybackGeneration,
) -> PreparedPreviousAction {
    if should_rewind_instead_of_previous(ps.is_buffering, ps.position_secs) {
        let (clamped, playing, track_opt, duration_secs) = super::apply_seek_state(ps, 0.0);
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

pub(super) fn prepare_advance_next_if_current(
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

pub(super) fn enqueue_track_internal(
    app: &AppHandle,
    state: &SharedAppState,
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

pub(super) fn remove_from_queue_internal(
    app: &AppHandle,
    state: &SharedAppState,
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

pub(super) fn reorder_queue_internal(
    app: &AppHandle,
    state: &SharedAppState,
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

pub(super) fn clear_upcoming_queue_internal(
    app: &AppHandle,
    state: &SharedAppState,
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
