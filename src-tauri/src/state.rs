use crate::audio::cache::AudioCache;
use crate::audio::engine::{AudioCommand, AudioEngineHandle};
use crate::auth::AuthManager;
use crate::config::AppConfig;
use crate::models::{
    CollectionDetail, LastSessionSnapshot, LibraryData, PlayerStateSnapshot, ResolvedAudioStream,
    ResolvedVideoStream, ShelfItem, TrackItem,
};
use crate::plugins::discord::DiscordHandle;
use crate::plugins::do_not_track::DoNotTrackGuard;
use crate::plugins::lyrics::LyricsService;
use parking_lot::Mutex;
use reqwest::Client;
use rustypipe::client::RustyPipe;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const FETCH_CACHE_TTL: Duration = Duration::from_secs(600);
const LIBRARY_CACHE_TTL: Duration = Duration::from_secs(300);
const MAX_CACHED_COLLECTIONS: usize = 64;
const MAX_CACHED_SEARCHES: usize = 48;
const MAX_AMBIENT_VIDEOS: usize = 8;

type CachedSearchResult = (Vec<TrackItem>, Vec<ShelfItem>);

#[derive(Default)]
pub struct FetchCache {
    collections: HashMap<(String, String), (Instant, CollectionDetail)>,
    searches: HashMap<String, (Instant, CachedSearchResult)>,
    library: Option<(Instant, LibraryData)>,
}

impl FetchCache {
    pub fn get_collection(&self, kind: &str, id: &str) -> Option<CollectionDetail> {
        let key = (kind.to_string(), id.to_string());
        self.collections
            .get(&key)
            .filter(|(ts, _)| ts.elapsed() < FETCH_CACHE_TTL)
            .map(|(_, detail)| detail.clone())
    }

    pub fn put_collection(&mut self, kind: &str, id: &str, detail: CollectionDetail) {
        if self.collections.len() >= MAX_CACHED_COLLECTIONS {
            if let Some(oldest) = self
                .collections
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
            {
                self.collections.remove(&oldest);
            }
        }
        self.collections
            .insert((kind.to_string(), id.to_string()), (Instant::now(), detail));
    }

    pub fn get_search(&self, query: &str) -> Option<(Vec<TrackItem>, Vec<ShelfItem>)> {
        let key = query.trim().to_lowercase();
        self.searches
            .get(&key)
            .filter(|(ts, _)| ts.elapsed() < FETCH_CACHE_TTL)
            .map(|(_, res)| res.clone())
    }

    pub fn put_search(&mut self, query: &str, res: (Vec<TrackItem>, Vec<ShelfItem>)) {
        let key = query.trim().to_lowercase();
        if self.searches.len() >= MAX_CACHED_SEARCHES {
            if let Some(oldest) = self
                .searches
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
            {
                self.searches.remove(&oldest);
            }
        }
        self.searches.insert(key, (Instant::now(), res));
    }

    pub fn get_library(&self) -> Option<LibraryData> {
        self.library
            .as_ref()
            .filter(|(ts, _)| ts.elapsed() < LIBRARY_CACHE_TTL)
            .map(|(_, data)| data.clone())
    }

    pub fn put_library(&mut self, data: LibraryData) {
        self.library = Some((Instant::now(), data));
    }

    pub fn invalidate_library(&mut self) {
        self.library = None;
    }

    pub fn clear(&mut self) {
        self.collections.clear();
        self.searches.clear();
        self.library = None;
    }
}

#[derive(Debug, Default)]
pub struct PlaybackGeneration(Arc<AtomicU64>);

impl PlaybackGeneration {
    pub fn new() -> Self {
        Self(Arc::new(AtomicU64::new(0)))
    }

    pub fn shared(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.0)
    }

    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn current(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.current() == generation
    }

    /// Atomically advance the generation only if it still equals `expected`.
    /// Returns `Some(new_generation)` on success, or `None` if another playback
    /// transition already superseded `expected`.
    pub fn advance_if_current(&self, expected: u64) -> Option<u64> {
        let next = expected.wrapping_add(1);
        self.0
            .compare_exchange(expected, next, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| next)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedWindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

pub fn should_prevent_exit_on_window_close(
    quitting: bool,
    recovering_main_window: bool,
    unload_webview_in_tray: bool,
) -> bool {
    !quitting && (recovering_main_window || unload_webview_in_tray)
}

pub struct AppState {
    pub config: Mutex<AppConfig>,
    pub app_data_dir: PathBuf,
    pub config_path: PathBuf,
    pub recent_path: PathBuf,
    pub session_path: PathBuf,
    pub http: Client,
    pub rustypipe: RustyPipe,
    pub auth: AuthManager,
    pub audio: AudioEngineHandle,
    pub audio_cache: AudioCache,
    pub lyrics: LyricsService,
    pub discord: DiscordHandle,
    pub dnt: DoNotTrackGuard,
    pub player_state: Mutex<PlayerStateSnapshot>,
    pub current_streams: Mutex<Vec<ResolvedAudioStream>>,
    pub ambient_videos: Mutex<HashMap<String, (Instant, ResolvedVideoStream)>>,
    pub fetch_cache: Mutex<FetchCache>,
    pub local_recent: Mutex<Vec<TrackItem>>,
    pub smtc: Mutex<Option<souvlaki::MediaControls>>,
    pub playback_generation: PlaybackGeneration,
    pub radio_expand_lock: tokio::sync::Mutex<()>,
    pub config_save_seq: AtomicU64,
    pub window_visible: AtomicBool,
    pub quitting: AtomicBool,
    pub saved_window_geometry: Mutex<Option<SavedWindowGeometry>>,
}

impl AppState {
    pub fn put_ambient_video(&self, key: String, stream: ResolvedVideoStream) {
        let mut map = self.ambient_videos.lock();
        if map.len() >= MAX_AMBIENT_VIDEOS {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        map.insert(key, (Instant::now(), stream));
    }

    pub fn get_ambient_video(&self, key: &str) -> Option<ResolvedVideoStream> {
        self.ambient_videos.lock().get(key).map(|(_, s)| s.clone())
    }
    pub fn next_playback_generation(&self) -> u64 {
        self.playback_generation.next()
    }

    pub fn current_playback_generation(&self) -> u64 {
        self.playback_generation.current()
    }

    pub fn is_playback_generation_current(&self, generation: u64) -> bool {
        self.playback_generation.is_current(generation)
    }

    pub fn advance_playback_generation_if_current(&self, expected: u64) -> Option<u64> {
        self.playback_generation.advance_if_current(expected)
    }

    pub fn persist_config(&self) {
        let cfg = self.config.lock().clone();
        if let Err(e) = cfg.save_to_file(&self.config_path) {
            tracing::warn!("Failed to persist config: {e}");
        }
    }

    pub fn schedule_persist_config(self: &Arc<Self>) {
        let seq = self.config_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let st = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(350)).await;
            if st.config_save_seq.load(Ordering::SeqCst) == seq {
                st.persist_config();
            }
        });
    }

    pub fn persist_session(&self) {
        let resume_enabled = self.config.lock().general.resume_last_session;
        if !resume_enabled {
            let _ = std::fs::remove_file(&self.session_path);
            return;
        }
        let session_opt = {
            let ps = self.player_state.lock();
            build_last_session_snapshot(&ps)
        };
        let Some(session) = session_opt else {
            return;
        };
        if let Ok(json) = serde_json::to_string(&session) {
            if let Err(e) = crate::config::atomic_write_file(&self.session_path, json.as_bytes()) {
                tracing::warn!("Failed to persist session: {e}");
            }
        }
    }

    pub fn push_recent(&self, track: TrackItem) {
        let mut recent = self.local_recent.lock();
        recent.retain(|t| t.video_id != track.video_id);
        recent.insert(0, track);
        recent.truncate(30);
        if let Ok(json) = serde_json::to_string_pretty(&*recent) {
            if let Err(e) = crate::config::atomic_write_file(&self.recent_path, json.as_bytes()) {
                tracing::warn!("Failed to persist recent tracks: {e}");
            }
        }
    }

    pub fn update_smtc_metadata(&self, track: &TrackItem) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            let cover = sanitize_artwork_url(&track.thumbnail_url);
            let dur = if track.duration_secs > 0 {
                Some(std::time::Duration::from_secs(track.duration_secs as u64))
            } else {
                None
            };
            let res = controls.set_metadata(souvlaki::MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artist),
                album: track.album.as_deref(),
                cover_url: cover,
                duration: dur,
            });
            if let Err(err) = res {
                tracing::warn!("SMTC set_metadata failed (retrying without cover): {err}");
                if cover.is_some() {
                    if let Err(retry_err) = controls.set_metadata(souvlaki::MediaMetadata {
                        title: Some(&track.title),
                        artist: Some(&track.artist),
                        album: track.album.as_deref(),
                        cover_url: None,
                        duration: dur,
                    }) {
                        tracing::warn!("SMTC set_metadata retry failed: {retry_err}");
                    }
                }
            }
        }
    }

    pub fn update_smtc_playback(&self, is_playing: bool, position_secs: f64) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            let pos = Some(souvlaki::MediaPosition(std::time::Duration::from_secs_f64(
                position_secs.max(0.0),
            )));
            let playback = if is_playing {
                souvlaki::MediaPlayback::Playing { progress: pos }
            } else {
                souvlaki::MediaPlayback::Paused { progress: pos }
            };
            if let Err(err) = controls.set_playback(playback) {
                tracing::warn!("SMTC set_playback failed: {err}");
            }
        }
    }

    pub fn update_smtc_stopped(&self) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            if let Err(err) = controls.set_playback(souvlaki::MediaPlayback::Stopped) {
                tracing::warn!("SMTC set_playback(Stopped) failed: {err}");
            }
        }
    }

    pub fn apply_volume(&self, volume_percent: f32, muted: bool) {
        let clamped = (volume_percent.clamp(0.0, 100.0) * 10.0).round() / 10.0;
        let exp = {
            let mut cfg = self.config.lock();
            cfg.precise_volume.saved_volume = clamped;
            cfg.precise_volume.exponential_curve
        };
        {
            let mut ps = self.player_state.lock();
            ps.volume_percent = clamped;
            ps.is_muted = muted;
        }
        self.audio.send(AudioCommand::SetVolume {
            volume_percent: clamped,
            exponential: exp,
            muted,
        });
    }
}

pub type SharedAppState = Arc<AppState>;

const MAX_SESSION_QUEUE_ITEMS: usize = 50;

pub fn build_last_session_snapshot(ps: &PlayerStateSnapshot) -> Option<LastSessionSnapshot> {
    let current = ps.current_track.clone()?;
    let dur = ps.duration_secs.max(current.duration_secs as f64);
    let pos = if !ps.position_secs.is_finite()
        || ps.position_secs < 0.0
        || (dur > 3.0 && ps.position_secs >= dur - 2.5)
    {
        0.0
    } else {
        ps.position_secs
    };

    let (queue, queue_index) = if ps.queue.is_empty() {
        (vec![current.clone()], 0)
    } else if ps.queue.len() <= MAX_SESSION_QUEUE_ITEMS {
        let idx = ps.queue_index.min(ps.queue.len().saturating_sub(1));
        (ps.queue.clone(), idx)
    } else {
        let idx = ps.queue_index.min(ps.queue.len().saturating_sub(1));
        let half = MAX_SESSION_QUEUE_ITEMS / 2;
        let start = idx
            .saturating_sub(half)
            .min(ps.queue.len().saturating_sub(MAX_SESSION_QUEUE_ITEMS));
        let end = (start + MAX_SESSION_QUEUE_ITEMS).min(ps.queue.len());
        (ps.queue[start..end].to_vec(), idx - start)
    };

    Some(LastSessionSnapshot {
        current_track: current,
        position_secs: pos,
        duration_secs: dur,
        queue,
        queue_index,
        repeat_mode: ps.repeat_mode.clone(),
        shuffle: ps.shuffle,
    })
}

fn sanitize_artwork_url(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if crate::ytm::is_valid_https_stream_url(trimmed) {
        Some(trimmed)
    } else {
        None
    }
}

pub fn load_last_session(path: &Path) -> Option<LastSessionSnapshot> {
    let raw = std::fs::read_to_string(path).ok()?;
    let session = serde_json::from_str::<LastSessionSnapshot>(&raw).ok()?;
    if !crate::ytm::is_valid_youtube_id(&session.current_track.video_id) {
        return None;
    }
    Some(session)
}

pub fn apply_last_session(ps: &mut PlayerStateSnapshot, session: LastSessionSnapshot) {
    if !crate::ytm::is_valid_youtube_id(&session.current_track.video_id) {
        return;
    }

    let dur = session
        .duration_secs
        .max(session.current_track.duration_secs as f64);
    let pos = if !session.position_secs.is_finite()
        || session.position_secs < 0.0
        || (dur > 3.0 && session.position_secs >= dur - 2.5)
    {
        0.0
    } else {
        session.position_secs
    };

    let filtered_queue: Vec<TrackItem> = session
        .queue
        .into_iter()
        .filter(|t| crate::ytm::is_valid_youtube_id(&t.video_id))
        .collect();
    let queue = if filtered_queue.is_empty() {
        vec![session.current_track.clone()]
    } else {
        filtered_queue
    };
    let queue_index = if queue
        .get(session.queue_index)
        .is_some_and(|t| t.video_id == session.current_track.video_id)
    {
        session.queue_index
    } else {
        queue
            .iter()
            .position(|t| t.video_id == session.current_track.video_id)
            .unwrap_or_else(|| session.queue_index.min(queue.len().saturating_sub(1)))
    };

    ps.current_track = Some(session.current_track);
    ps.is_playing = false;
    ps.is_buffering = false;
    ps.position_secs = pos;
    ps.duration_secs = dur;
    ps.queue = queue;
    ps.queue_index = queue_index;
    ps.repeat_mode = match session.repeat_mode.as_str() {
        "all" | "one" => session.repeat_mode,
        _ => "off".into(),
    };
    ps.shuffle = session.shuffle;
}

#[cfg(test)]
mod tests {
    use super::{
        FetchCache, MAX_CACHED_COLLECTIONS, MAX_CACHED_SEARCHES, PlaybackGeneration,
        apply_last_session, build_last_session_snapshot, load_last_session, sanitize_artwork_url,
    };
    use crate::models::{
        CollectionDetail, LastSessionSnapshot, PlayerStateSnapshot, ShelfItem, TrackItem,
    };
    use std::time::Duration;

    fn make_track(i: usize) -> TrackItem {
        TrackItem {
            video_id: format!("vid_{i:04}"),
            title: format!("Song {i}"),
            artist: "Artist".into(),
            artist_id: None,
            album: None,
            album_id: None,
            duration_secs: 200,
            thumbnail_url: String::new(),
        }
    }

    fn make_shelf_item(i: usize) -> ShelfItem {
        ShelfItem {
            id: format!("col_{i:04}"),
            title: format!("Album {i}"),
            subtitle: "Artist".into(),
            thumbnail_url: String::new(),
            kind: "album".into(),
            video_id: None,
            duration_secs: None,
            artist_id: None,
        }
    }

    fn make_collection(i: usize) -> CollectionDetail {
        CollectionDetail {
            id: format!("col_{i:04}"),
            title: format!("Collection {i}"),
            subtitle: "Subtitle".into(),
            thumbnail_url: String::new(),
            kind: "album".into(),
            tracks: vec![make_track(i)],
            description: None,
            subscriber_count: None,
            albums: Vec::new(),
            singles: Vec::new(),
            playlists: Vec::new(),
            similar_artists: Vec::new(),
        }
    }

    #[test]
    fn playback_generation_is_monotonic_and_invalidates_previous() {
        let tracker = PlaybackGeneration::new();
        assert_eq!(tracker.current(), 0);
        assert!(tracker.is_current(0));

        let first = tracker.next();
        assert_eq!(first, 1);
        assert_eq!(tracker.current(), first);
        assert!(tracker.is_current(first));
        assert!(!tracker.is_current(0));

        let second = tracker.next();
        assert!(second > first);
        assert_eq!(second, 2);
        assert!(tracker.is_current(second));
        assert!(!tracker.is_current(first));
    }

    #[test]
    fn last_session_snapshot_windows_large_queue_and_restores_paused() {
        let queue: Vec<TrackItem> = (0..80).map(make_track).collect();
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[60].clone()),
            is_playing: true,
            position_secs: 84.5,
            duration_secs: 200.0,
            queue,
            queue_index: 60,
            repeat_mode: "all".into(),
            shuffle: true,
            ..Default::default()
        };

        let snap = build_last_session_snapshot(&ps).expect("session snapshot");
        assert_eq!(snap.queue.len(), 50);
        assert_eq!(snap.queue[snap.queue_index].video_id, "vid_0060");
        assert!((snap.position_secs - 84.5).abs() < 0.01);

        let mut restored = PlayerStateSnapshot::default();
        apply_last_session(&mut restored, snap);
        assert!(!restored.is_playing);
        assert_eq!(
            restored.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("vid_0060")
        );
        assert!((restored.position_secs - 84.5).abs() < 0.01);
        assert_eq!(restored.repeat_mode, "all");
        assert!(restored.shuffle);

        // Near-EOF positions rewind to 0 so pressing Play starts cleanly from the beginning
        ps.position_secs = 199.0;
        let eof_snap = build_last_session_snapshot(&ps).expect("eof snap");
        assert_eq!(eof_snap.position_secs, 0.0);
    }

    #[test]
    fn window_visibility_atomic_defaults_visible_and_toggles() {
        let visible = std::sync::atomic::AtomicBool::new(true);
        assert!(visible.load(std::sync::atomic::Ordering::Relaxed));

        visible.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(!visible.load(std::sync::atomic::Ordering::Relaxed));

        visible.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(visible.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn fetch_cache_normalizes_search_keys_evicts_at_capacity_and_clears() {
        let mut cache = FetchCache::default();
        let initial_tracks = vec![make_track(1)];
        let initial_collections = vec![make_shelf_item(1)];
        cache.put_search(
            "  AURORA  ",
            (initial_tracks.clone(), initial_collections.clone()),
        );

        let (hit_tracks, hit_collections) = cache
            .get_search("aurora")
            .expect("case-insensitive trimmed search hit");
        assert_eq!(hit_tracks.len(), 1);
        assert_eq!(hit_tracks[0].video_id, "vid_0001");
        assert_eq!(hit_collections.len(), 1);
        assert_eq!(hit_collections[0].id, "col_0001");

        // Fill search cache past MAX_CACHED_SEARCHES and verify capacity cap + newest entries kept.
        cache.clear();
        for i in 0..MAX_CACHED_SEARCHES {
            cache.put_search(&format!("query-{i}"), (vec![make_track(i)], Vec::new()));
        }
        std::thread::sleep(Duration::from_millis(2));
        for i in MAX_CACHED_SEARCHES..(MAX_CACHED_SEARCHES + 5) {
            cache.put_search(&format!("query-{i}"), (vec![make_track(i)], Vec::new()));
        }
        assert!(cache.searches.len() <= MAX_CACHED_SEARCHES);
        for i in MAX_CACHED_SEARCHES..(MAX_CACHED_SEARCHES + 5) {
            let (tracks, _) = cache
                .get_search(&format!("query-{i}"))
                .expect("newest search entry should remain cached");
            assert_eq!(tracks[0].video_id, format!("vid_{i:04}"));
        }

        // Fill collection cache past MAX_CACHED_COLLECTIONS and verify capacity cap + newest entries kept.
        for i in 0..MAX_CACHED_COLLECTIONS {
            cache.put_collection("album", &format!("id-{i}"), make_collection(i));
        }
        std::thread::sleep(Duration::from_millis(2));
        for i in MAX_CACHED_COLLECTIONS..(MAX_CACHED_COLLECTIONS + 5) {
            cache.put_collection("album", &format!("id-{i}"), make_collection(i));
        }
        assert!(cache.collections.len() <= MAX_CACHED_COLLECTIONS);
        for i in MAX_CACHED_COLLECTIONS..(MAX_CACHED_COLLECTIONS + 5) {
            let detail = cache
                .get_collection("album", &format!("id-{i}"))
                .expect("newest collection entry should remain cached");
            assert_eq!(detail.id, format!("col_{i:04}"));
        }

        // Clear removes both search and collection entries.
        let newest_search = format!("query-{}", MAX_CACHED_SEARCHES + 4);
        let newest_collection = format!("id-{}", MAX_CACHED_COLLECTIONS + 4);
        cache.clear();
        assert!(cache.get_search(&newest_search).is_none());
        assert!(cache.get_collection("album", &newest_collection).is_none());
    }

    #[test]
    fn apply_last_session_handles_out_of_bounds_index_and_empty_queue_safely() {
        let track_a = make_track(1);
        let track_b = make_track(2);
        let mut ps = PlayerStateSnapshot {
            is_playing: true,
            is_buffering: true,
            ..Default::default()
        };

        let malformed = LastSessionSnapshot {
            current_track: track_b.clone(),
            position_secs: -10.0,
            duration_secs: 180.0,
            queue: vec![track_a.clone(), track_b.clone()],
            queue_index: 99,
            repeat_mode: "invalid-mode".into(),
            shuffle: true,
        };
        apply_last_session(&mut ps, malformed);

        assert!(!ps.is_playing);
        assert!(!ps.is_buffering);
        assert!(ps.queue_index < ps.queue.len());
        assert_eq!(ps.queue_index, 1);
        assert!(ps.position_secs >= 0.0);
        assert_eq!(ps.position_secs, 0.0);
        assert_eq!(ps.repeat_mode, "off");
        assert!(ps.shuffle);
        assert_eq!(
            ps.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("vid_0002")
        );

        // Empty queue falls back to a single-track queue with index 0 and consistent current_track.
        let empty_queue_session = LastSessionSnapshot {
            current_track: track_a.clone(),
            position_secs: 42.0,
            duration_secs: 200.0,
            queue: Vec::new(),
            queue_index: 5,
            repeat_mode: "one".into(),
            shuffle: false,
        };
        apply_last_session(&mut ps, empty_queue_session);

        assert!(!ps.is_playing);
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "vid_0001");
        assert_eq!(ps.queue_index, 0);
        assert_eq!(
            ps.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("vid_0001")
        );
        assert_eq!(ps.position_secs, 42.0);
        assert_eq!(ps.repeat_mode, "one");
    }

    #[test]
    fn apply_last_session_rejects_invalid_video_ids_and_filters_invalid_queue_entries() {
        let mut invalid_track = make_track(1);
        invalid_track.video_id = "abc&evil=1".into();

        let mut ps = PlayerStateSnapshot::default();
        let invalid_session = LastSessionSnapshot {
            current_track: invalid_track.clone(),
            position_secs: 15.0,
            duration_secs: 200.0,
            queue: vec![invalid_track.clone(), make_track(2)],
            queue_index: 0,
            repeat_mode: "all".into(),
            shuffle: true,
        };
        apply_last_session(&mut ps, invalid_session.clone());
        assert!(ps.current_track.is_none());
        assert!(ps.queue.is_empty());

        // load_last_session also rejects a persisted snapshot with an invalid current_track.video_id
        let temp_path = std::env::temp_dir().join(format!(
            "bragi-invalid-last-session-{}.json",
            std::process::id()
        ));
        let serialized = serde_json::to_string(&invalid_session).expect("serialize session");
        std::fs::write(&temp_path, serialized).expect("write temp session");
        let loaded = load_last_session(&temp_path);
        let _ = std::fs::remove_file(&temp_path);
        assert!(loaded.is_none());

        // Valid current track with a mixed queue drops invalid items and keeps a valid queue_index.
        let valid_a = make_track(10);
        let valid_b = make_track(11);
        let mut bad_q = make_track(12);
        bad_q.video_id = "../traverse".into();

        let mixed_session = LastSessionSnapshot {
            current_track: valid_b.clone(),
            position_secs: 30.0,
            duration_secs: 200.0,
            queue: vec![
                bad_q.clone(),
                valid_a.clone(),
                valid_b.clone(),
                invalid_track,
            ],
            queue_index: 2,
            repeat_mode: "off".into(),
            shuffle: false,
        };
        apply_last_session(&mut ps, mixed_session);
        assert_eq!(
            ps.current_track.as_ref().map(|t| t.video_id.as_str()),
            Some("vid_0011")
        );
        assert_eq!(ps.queue.len(), 2);
        assert_eq!(ps.queue[0].video_id, "vid_0010");
        assert_eq!(ps.queue[1].video_id, "vid_0011");
        assert_eq!(ps.queue_index, 1);

        // If every queue item is invalid, fallback to single-item queue containing current_track.
        let all_bad_queue_session = LastSessionSnapshot {
            current_track: valid_a.clone(),
            position_secs: 12.0,
            duration_secs: 200.0,
            queue: vec![bad_q],
            queue_index: 0,
            repeat_mode: "off".into(),
            shuffle: false,
        };
        apply_last_session(&mut ps, all_bad_queue_session);
        assert_eq!(ps.queue.len(), 1);
        assert_eq!(ps.queue[0].video_id, "vid_0010");
        assert_eq!(ps.queue_index, 0);
    }

    #[test]
    fn sanitize_artwork_url_allows_public_https_and_rejects_http_or_loopback() {
        assert_eq!(
            sanitize_artwork_url("  https://lh3.googleusercontent.com/cover  "),
            Some("https://lh3.googleusercontent.com/cover")
        );
        assert_eq!(sanitize_artwork_url("http://i.ytimg.com/a.jpg"), None);
        assert_eq!(sanitize_artwork_url("https://127.0.0.1/a.png"), None);
        assert_eq!(sanitize_artwork_url("file:///C:/a.png"), None);
        assert_eq!(sanitize_artwork_url(""), None);
    }

    #[test]
    fn playback_generation_advance_if_current_succeeds_only_when_uncontested() {
        let generation = PlaybackGeneration::new();
        let g1 = generation.next();
        assert_eq!(generation.advance_if_current(g1), Some(g1 + 1));
        assert_eq!(generation.current(), g1 + 1);
        // Superseded caller with stale expected generation is rejected without mutating state.
        assert_eq!(generation.advance_if_current(g1), None);
        assert_eq!(generation.current(), g1 + 1);
    }

    #[test]
    fn fetch_cache_stores_normalizes_invalidates_library_and_clears_entries() {
        let mut cache = FetchCache::default();
        let track = make_track(1);

        cache.put_search("  Yeat  ", (vec![track.clone()], Vec::new()));
        assert_eq!(cache.get_search("yeat").unwrap().0.len(), 1);

        let detail = CollectionDetail {
            id: "PL123".into(),
            kind: "playlist".into(),
            title: "My Playlist".into(),
            subtitle: "1 track".into(),
            thumbnail_url: String::new(),
            tracks: vec![track.clone()],
            description: None,
            subscriber_count: None,
            albums: Vec::new(),
            singles: Vec::new(),
            playlists: Vec::new(),
            similar_artists: Vec::new(),
        };
        cache.put_collection("playlist", "PL123", detail);
        assert!(cache.get_collection("playlist", "PL123").is_some());
        assert!(cache.get_collection("album", "PL123").is_none());

        cache.put_library(super::LibraryData {
            liked_tracks: vec![track],
            playlists: Vec::new(),
            history: Vec::new(),
            local_recent: Vec::new(),
            sync_notice: None,
        });
        assert_eq!(cache.get_library().unwrap().liked_tracks.len(), 1);

        // invalidate_library clears only library while preserving search & collection caches
        cache.invalidate_library();
        assert!(cache.get_library().is_none());
        assert!(cache.get_search("yeat").is_some());
        assert!(cache.get_collection("playlist", "PL123").is_some());

        // clear wipes all caches
        cache.clear();
        assert!(cache.get_search("yeat").is_none());
        assert!(cache.get_collection("playlist", "PL123").is_none());
    }

    #[test]
    fn exit_prevention_allows_explicit_quit_and_protects_ephemeral_tray_or_recovery() {
        assert!(!super::should_prevent_exit_on_window_close(
            true, false, false
        ));
        assert!(!super::should_prevent_exit_on_window_close(
            true, true, false
        ));
        assert!(!super::should_prevent_exit_on_window_close(
            true, false, true
        ));
        assert!(!super::should_prevent_exit_on_window_close(
            true, true, true
        ));

        assert!(!super::should_prevent_exit_on_window_close(
            false, false, false
        ));
        assert!(super::should_prevent_exit_on_window_close(
            false, false, true
        ));
        assert!(super::should_prevent_exit_on_window_close(
            false, true, false
        ));
        assert!(super::should_prevent_exit_on_window_close(
            false, true, true
        ));
    }
}
