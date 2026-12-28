use crate::audio::cache::AudioCache;
use crate::audio::engine::{AudioCommand, AudioEngineHandle};
use crate::auth::AuthManager;
use crate::config::{AppConfig, CodecPreference, QualityPreference, SponsorBlockConfig};
use crate::models::{
    AudioStreamInfo, CollectionDetail, DeepLinkTarget, HomeShelf, LastSessionSnapshot, LibraryData,
    PlayerStateSnapshot, ResolvedAudioStream, ResolvedVideoStream, ShelfItem, SponsorSegment,
    TrackItem,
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
const AMBIENT_VIDEO_TTL: Duration = Duration::from_secs(25 * 60);
const PREFETCH_STREAM_TTL: Duration = Duration::from_secs(25 * 60);
const STREAM_RECOVERY_WINDOW: Duration = Duration::from_secs(60);
const MAX_STREAM_RECOVERY_ATTEMPTS: u8 = 2;

type CachedSearchResult = (Vec<TrackItem>, Vec<ShelfItem>);

#[derive(Default)]
pub struct FetchCache {
    collections: HashMap<(String, String), (Instant, CollectionDetail)>,
    searches: HashMap<String, (Instant, CachedSearchResult)>,
    library: Option<(Instant, LibraryData)>,
    home: Option<(Instant, Vec<HomeShelf>)>,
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
        if self.collections.len() >= MAX_CACHED_COLLECTIONS
            && let Some(oldest) = self
                .collections
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            self.collections.remove(&oldest);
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
        if self.searches.len() >= MAX_CACHED_SEARCHES
            && let Some(oldest) = self
                .searches
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            self.searches.remove(&oldest);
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

    pub fn get_home(&self) -> Option<Vec<HomeShelf>> {
        self.home
            .as_ref()
            .filter(|(ts, _)| ts.elapsed() < FETCH_CACHE_TTL)
            .map(|(_, shelves)| shelves.clone())
    }

    pub fn put_home(&mut self, shelves: Vec<HomeShelf>) {
        self.home = Some((Instant::now(), shelves));
    }

    pub fn clear(&mut self) {
        self.collections.clear();
        self.searches.clear();
        self.library = None;
        self.home = None;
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
    window_parked_in_tray: bool,
) -> bool {
    !quitting && (recovering_main_window || unload_webview_in_tray || window_parked_in_tray)
}

#[derive(Debug, Clone)]
pub struct PrefetchedTrack {
    pub video_id: String,
    pub quality_pref: QualityPreference,
    pub codec_pref: CodecPreference,
    pub chosen: ResolvedAudioStream,
    pub available: Vec<AudioStreamInfo>,
    pub segments: Vec<SponsorSegment>,
    pub fetched_at: Instant,
}

#[derive(Default)]
pub struct NextTrackPrefetchState {
    pub epoch: u64,
    pub in_flight_key: Option<(u64, u64, String)>,
    pub suppressed_key: Option<(u64, u64, String)>,
    pub ready: Option<PrefetchedTrack>,
}

impl NextTrackPrefetchState {
    pub fn should_start(
        &self,
        generation: u64,
        video_id: &str,
        q_pref: QualityPreference,
        c_pref: CodecPreference,
    ) -> bool {
        if self
            .in_flight_key
            .as_ref()
            .is_some_and(|(g, ep, id)| *g == generation && *ep == self.epoch && id == video_id)
        {
            return false;
        }
        if self
            .suppressed_key
            .as_ref()
            .is_some_and(|(g, ep, id)| *g == generation && *ep == self.epoch && id == video_id)
        {
            return false;
        }
        if self.ready.as_ref().is_some_and(|entry| {
            entry.video_id == video_id
                && entry.quality_pref == q_pref
                && entry.codec_pref == c_pref
                && entry.fetched_at.elapsed() < PREFETCH_STREAM_TTL
        }) {
            return false;
        }
        true
    }

    pub fn begin_attempt(
        &mut self,
        generation: u64,
        video_id: &str,
        q_pref: QualityPreference,
        c_pref: CodecPreference,
    ) -> Option<u64> {
        if !self.should_start(generation, video_id, q_pref, c_pref) {
            return None;
        }
        let epoch = self.epoch;
        self.in_flight_key = Some((generation, epoch, video_id.to_string()));
        Some(epoch)
    }

    pub fn finish_suppressed(&mut self, generation: u64, epoch: u64, video_id: &str) {
        if self.epoch == epoch
            && self
                .in_flight_key
                .as_ref()
                .is_some_and(|(g, ep, id)| *g == generation && *ep == epoch && id == video_id)
        {
            self.in_flight_key = None;
            self.suppressed_key = Some((generation, epoch, video_id.to_string()));
        }
    }

    pub fn finish_ready(&mut self, generation: u64, epoch: u64, track: PrefetchedTrack) -> bool {
        if self.epoch == epoch
            && self.in_flight_key.as_ref().is_some_and(|(g, ep, id)| {
                *g == generation && *ep == epoch && id == &track.video_id
            })
        {
            self.in_flight_key = None;
            self.ready = Some(track);
            true
        } else {
            false
        }
    }

    pub fn clear_in_flight_if_matches(&mut self, generation: u64, epoch: u64, video_id: &str) {
        if self.epoch == epoch
            && self
                .in_flight_key
                .as_ref()
                .is_some_and(|(g, ep, id)| *g == generation && *ep == epoch && id == video_id)
        {
            self.in_flight_key = None;
        }
    }

    pub fn take_matching(
        &mut self,
        video_id: &str,
        q_pref: QualityPreference,
        c_pref: CodecPreference,
    ) -> Option<PrefetchedTrack> {
        if self
            .ready
            .as_ref()
            .is_some_and(|entry| entry.fetched_at.elapsed() >= PREFETCH_STREAM_TTL)
        {
            self.ready = None;
            return None;
        }
        let matches = self.ready.as_ref().is_some_and(|entry| {
            entry.video_id == video_id && entry.quality_pref == q_pref && entry.codec_pref == c_pref
        });
        if matches { self.ready.take() } else { None }
    }

    pub fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.in_flight_key = None;
        self.suppressed_key = None;
        self.ready = None;
    }

    pub fn invalidate_video(&mut self, video_id: &str) {
        if self
            .ready
            .as_ref()
            .is_some_and(|entry| entry.video_id == video_id)
        {
            self.ready = None;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryAttemptPlan {
    pub attempt_number: u8,
    pub deprioritized_sources: Vec<String>,
    pub prefer_alternate_codec_from: Option<String>,
}

#[derive(Debug, Default)]
pub struct StreamRecoveryBudget {
    video_id: String,
    window_start: Option<Instant>,
    attempts: u8,
    failed_sources: Vec<String>,
}

impl StreamRecoveryBudget {
    /// Claims up to `MAX_STREAM_RECOVERY_ATTEMPTS` (2) automatic mid-stream recoveries per track
    /// within a 60-second sliding window. Attempt #1 deprioritizes the failed client tier;
    /// Attempt #2 deprioritizes all previously failed tiers AND requests the alternate codec.
    pub fn try_claim(
        &mut self,
        video_id: &str,
        failed_source: Option<&str>,
        failed_codec: Option<&str>,
        now: Instant,
    ) -> Option<RecoveryAttemptPlan> {
        let same_window = self.video_id == video_id
            && self
                .window_start
                .is_some_and(|start| now.saturating_duration_since(start) < STREAM_RECOVERY_WINDOW);
        if !same_window {
            self.video_id = video_id.to_string();
            self.window_start = Some(now);
            self.attempts = 0;
            self.failed_sources.clear();
        }
        if self.attempts >= MAX_STREAM_RECOVERY_ATTEMPTS {
            return None;
        }
        self.attempts += 1;
        if let Some(src) = failed_source.map(str::trim).filter(|s| !s.is_empty())
            && !self
                .failed_sources
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(src))
        {
            self.failed_sources.push(src.to_string());
        }
        let prefer_alternate_codec_from = if self.attempts >= 2 {
            failed_codec
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        Some(RecoveryAttemptPlan {
            attempt_number: self.attempts,
            deprioritized_sources: self.failed_sources.clone(),
            prefer_alternate_codec_from,
        })
    }

    pub fn reset(&mut self) {
        self.video_id.clear();
        self.window_start = None;
        self.attempts = 0;
        self.failed_sources.clear();
    }
}

pub fn select_prefetch_candidate(
    ps: &PlayerStateSnapshot,
    position_secs: f64,
    duration_secs: f64,
) -> Option<String> {
    if !ps.is_playing || ps.is_buffering || ps.shuffle || ps.repeat_mode == "one" {
        return None;
    }
    if !duration_secs.is_finite() || !position_secs.is_finite() || duration_secs <= 25.0 {
        return None;
    }
    let remaining = duration_secs - position_secs;
    if !(1.0..=18.0).contains(&remaining) {
        return None;
    }
    let target_idx = match ps.queue_index.checked_add(1) {
        Some(next_idx) if next_idx < ps.queue.len() => next_idx,
        _ if ps.repeat_mode == "all" && ps.queue.len() > 1 => 0,
        _ => return None,
    };
    let target = ps.queue.get(target_idx)?;
    if ps.current_track.as_ref().map(|t| t.video_id.as_str()) == Some(target.video_id.as_str()) {
        return None;
    }
    if !crate::ytm::is_valid_youtube_id(&target.video_id) {
        return None;
    }
    Some(target.video_id.clone())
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
    pub has_loaded_stream: AtomicBool,
    pub ambient_videos: Mutex<HashMap<String, (Instant, ResolvedVideoStream)>>,
    pub fetch_cache: Mutex<FetchCache>,
    pub local_recent: Mutex<Vec<TrackItem>>,
    pub smtc: Mutex<Option<souvlaki::MediaControls>>,
    pub playback_generation: PlaybackGeneration,
    pub radio_expand_lock: tokio::sync::Mutex<()>,
    pub config_save_seq: Arc<AtomicU64>,
    pub quality_switch_seq: AtomicU64,
    pub sponsorblock_seq: AtomicU64,
    pub window_visible: AtomicBool,
    pub quitting: AtomicBool,
    pub window_parked_in_tray: AtomicBool,
    pub saved_window_geometry: Mutex<Option<SavedWindowGeometry>>,
    pub next_prefetch: Mutex<NextTrackPrefetchState>,
    pub stream_recovery: Mutex<StreamRecoveryBudget>,
    pub pending_deep_link: Mutex<Option<DeepLinkTarget>>,
}

pub(crate) fn sponsorblock_config_matches(
    live: &SponsorBlockConfig,
    snapshot: &SponsorBlockConfig,
) -> bool {
    live.enabled == snapshot.enabled
        && live.categories == snapshot.categories
        && live.api_url == snapshot.api_url
}

pub(crate) struct SponsorBlockRefreshGuard<'a> {
    pub expected_generation: u64,
    pub expected_sb_seq: u64,
    pub video_id: &'a str,
    pub snapshot_sb: &'a SponsorBlockConfig,
}

pub(crate) fn should_apply_sponsorblock_segments(
    ps: &PlayerStateSnapshot,
    playback_generation: &PlaybackGeneration,
    sponsorblock_seq: &AtomicU64,
    live_sb: &SponsorBlockConfig,
    guard: &SponsorBlockRefreshGuard<'_>,
) -> bool {
    playback_generation.is_current(guard.expected_generation)
        && sponsorblock_seq.load(Ordering::SeqCst) == guard.expected_sb_seq
        && ps
            .current_track
            .as_ref()
            .is_some_and(|t| t.video_id == guard.video_id)
        && live_sb.enabled
        && !live_sb.categories.is_empty()
        && sponsorblock_config_matches(live_sb, guard.snapshot_sb)
}

pub(crate) fn get_ambient_video_at(
    map: &mut HashMap<String, (Instant, ResolvedVideoStream)>,
    key: &str,
    now: Instant,
) -> Option<ResolvedVideoStream> {
    if let Some((ts, _)) = map.get(key)
        && now.saturating_duration_since(*ts) >= AMBIENT_VIDEO_TTL
    {
        map.remove(key);
        return None;
    }
    map.get(key).map(|(_, s)| s.clone())
}

pub(crate) fn remove_ambient_video_from_map(
    map: &mut HashMap<String, (Instant, ResolvedVideoStream)>,
    key: &str,
) -> Option<ResolvedVideoStream> {
    map.remove(key).map(|(_, s)| s)
}

impl AppState {
    pub fn has_loaded_stream(&self) -> bool {
        self.has_loaded_stream.load(Ordering::Acquire)
    }

    pub fn set_has_loaded_stream(&self, loaded: bool) {
        self.has_loaded_stream.store(loaded, Ordering::Release);
    }

    pub fn put_ambient_video(&self, key: String, stream: ResolvedVideoStream) {
        let now = Instant::now();
        let mut map = self.ambient_videos.lock();
        map.retain(|_, (ts, _)| now.saturating_duration_since(*ts) < AMBIENT_VIDEO_TTL);
        if map.len() >= MAX_AMBIENT_VIDEOS
            && let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        map.insert(key, (now, stream));
    }

    pub fn get_ambient_video(&self, key: &str) -> Option<ResolvedVideoStream> {
        let mut map = self.ambient_videos.lock();
        get_ambient_video_at(&mut map, key, Instant::now())
    }

    pub fn remove_ambient_video(&self, key: &str) {
        let mut map = self.ambient_videos.lock();
        remove_ambient_video_from_map(&mut map, key);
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

    fn config_write_lock() -> &'static Mutex<()> {
        static CONFIG_WRITE_LOCK: Mutex<()> = Mutex::new(());
        &CONFIG_WRITE_LOCK
    }

    pub fn persist_config(&self) {
        let _guard = Self::config_write_lock().lock();
        self.config_save_seq.fetch_add(1, Ordering::SeqCst);
        let cfg = self.config.lock().clone();
        if let Err(e) = cfg.save_to_file(&self.config_path) {
            tracing::warn!("Failed to persist config: {e}");
        }
    }

    pub fn persist_config_async(&self) {
        let (seq, cfg) = {
            let guard = self.config.lock();
            let seq = self.config_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
            (seq, guard.clone())
        };
        let seq_ref = Arc::clone(&self.config_save_seq);
        let path = self.config_path.clone();
        let task = move || {
            write_config_if_current(&cfg, &path, &seq_ref, seq);
        };
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn_blocking(task);
        } else if cfg!(not(test)) {
            tauri::async_runtime::spawn_blocking(task);
        } else {
            task();
        }
    }

    pub fn schedule_persist_config(self: &Arc<Self>) {
        let seq = self.config_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let st = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(350)).await;
            if st.config_save_seq.load(Ordering::SeqCst) == seq {
                let _ = tokio::task::spawn_blocking(move || {
                    if st.config_save_seq.load(Ordering::SeqCst) == seq {
                        let cfg = {
                            let guard = st.config.lock();
                            if st.config_save_seq.load(Ordering::SeqCst) != seq {
                                return;
                            }
                            guard.clone()
                        };
                        write_config_if_current(&cfg, &st.config_path, &st.config_save_seq, seq);
                    }
                })
                .await;
            }
        });
    }

    pub fn persist_session(&self) {
        Self::session_save_seq().fetch_add(1, Ordering::SeqCst);
        self.audio_cache.flush_index_if_dirty();
        let resume_enabled = self.config.lock().general.resume_last_session;
        let _guard = Self::session_write_lock().lock();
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
        if let Ok(json) = serde_json::to_string(&session)
            && let Err(e) = crate::config::atomic_write_file(&self.session_path, json.as_bytes())
        {
            tracing::warn!("Failed to persist session: {e}");
        }
    }

    fn session_save_seq() -> &'static AtomicU64 {
        static SESSION_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
        &SESSION_SAVE_SEQ
    }

    fn session_write_lock() -> &'static Mutex<()> {
        static SESSION_WRITE_LOCK: Mutex<()> = Mutex::new(());
        &SESSION_WRITE_LOCK
    }

    pub fn persist_session_async(&self) {
        let resume_enabled = self.config.lock().general.resume_last_session;
        let seq = Self::session_save_seq().fetch_add(1, Ordering::SeqCst) + 1;
        let path = self.session_path.clone();

        if !resume_enabled {
            let task = move || {
                let _guard = Self::session_write_lock().lock();
                if Self::session_save_seq().load(Ordering::SeqCst) == seq {
                    let _ = std::fs::remove_file(&path);
                }
            };
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn_blocking(task);
            } else if cfg!(not(test)) {
                tauri::async_runtime::spawn_blocking(task);
            } else {
                task();
            }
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
            let task = move || {
                let _guard = Self::session_write_lock().lock();
                if Self::session_save_seq().load(Ordering::SeqCst) == seq
                    && let Err(e) = crate::config::atomic_write_file(&path, json.as_bytes())
                {
                    tracing::warn!("Failed to persist session: {e}");
                }
            };
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn_blocking(task);
            } else if cfg!(not(test)) {
                tauri::async_runtime::spawn_blocking(task);
            } else {
                task();
            }
        }
    }

    pub fn push_recent(&self, track: TrackItem) {
        static RECENT_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
        static RECENT_WRITE_LOCK: Mutex<()> = Mutex::new(());

        let json = {
            let mut recent = self.local_recent.lock();
            recent.retain(|t| t.video_id != track.video_id);
            recent.insert(0, track);
            recent.truncate(30);
            serde_json::to_string_pretty(&*recent).ok()
        };
        let Some(json) = json else {
            return;
        };
        let seq = RECENT_SAVE_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
        let path = self.recent_path.clone();
        let task = move || {
            let _guard = RECENT_WRITE_LOCK.lock();
            if RECENT_SAVE_SEQ.load(Ordering::SeqCst) == seq
                && let Err(e) = crate::config::atomic_write_file(&path, json.as_bytes())
            {
                tracing::warn!("Failed to persist recent tracks: {e}");
            }
        };
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn_blocking(task);
        } else if cfg!(not(test)) {
            tauri::async_runtime::spawn_blocking(task);
        } else {
            task();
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
                cover_url: cover.as_deref(),
                duration: dur,
            });
            if let Err(err) = res {
                tracing::warn!("SMTC set_metadata failed (retrying without cover): {err}");
                if cover.is_some()
                    && let Err(retry_err) = controls.set_metadata(souvlaki::MediaMetadata {
                        title: Some(&track.title),
                        artist: Some(&track.artist),
                        album: track.album.as_deref(),
                        cover_url: None,
                        duration: dur,
                    })
                {
                    tracing::warn!("SMTC set_metadata retry failed: {retry_err}");
                }
            }
        }
    }

    pub fn update_smtc_playback(&self, is_playing: bool, position_secs: f64) {
        if let Some(controls) = self.smtc.lock().as_mut() {
            let safe_secs = safe_smtc_duration_secs(position_secs);
            let pos = Some(souvlaki::MediaPosition(std::time::Duration::from_secs_f64(
                safe_secs,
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
        if let Some(controls) = self.smtc.lock().as_mut()
            && let Err(err) = controls.set_playback(souvlaki::MediaPlayback::Stopped)
        {
            tracing::warn!("SMTC set_playback(Stopped) failed: {err}");
        }
    }

    pub fn apply_volume(&self, volume_percent: f32, muted: bool) {
        if !volume_percent.is_finite() {
            return;
        }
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

pub(crate) fn write_config_if_current(
    cfg: &AppConfig,
    path: &Path,
    seq_counter: &AtomicU64,
    expected_seq: u64,
) -> bool {
    let _guard = AppState::config_write_lock().lock();
    if seq_counter.load(Ordering::SeqCst) != expected_seq {
        return false;
    }
    if let Err(e) = cfg.save_to_file(path) {
        tracing::warn!("Failed to persist config: {e}");
    }
    true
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

fn sanitize_artwork_url(raw: &str) -> Option<String> {
    crate::ytm::sanitize_artwork_url(raw)
}

pub(crate) fn safe_smtc_duration_secs(position_secs: f64) -> f64 {
    if position_secs.is_finite() {
        position_secs.clamp(0.0, 86_400.0 * 365.0)
    } else {
        0.0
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
        FetchCache, MAX_CACHED_COLLECTIONS, MAX_CACHED_SEARCHES, NextTrackPrefetchState,
        PREFETCH_STREAM_TTL, PlaybackGeneration, PrefetchedTrack, apply_last_session,
        build_last_session_snapshot, load_last_session, safe_smtc_duration_secs,
        sanitize_artwork_url, select_prefetch_candidate,
    };
    use crate::config::{CodecPreference, QualityPreference};
    use crate::models::{
        AudioStreamInfo, CollectionDetail, HomeShelf, LastSessionSnapshot, PlayerStateSnapshot,
        ResolvedAudioStream, ShelfItem, SponsorSegment, TrackItem,
    };
    use std::time::{Duration, Instant};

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
    fn has_loaded_stream_atomic_defaults_false_and_transitions_cleanly() {
        let loaded = std::sync::atomic::AtomicBool::new(false);
        assert!(!loaded.load(std::sync::atomic::Ordering::Acquire));

        loaded.store(true, std::sync::atomic::Ordering::Release);
        assert!(loaded.load(std::sync::atomic::Ordering::Acquire));

        loaded.store(false, std::sync::atomic::Ordering::Release);
        assert!(!loaded.load(std::sync::atomic::Ordering::Acquire));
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
    fn sanitize_artwork_url_allows_google_yt_cdn_and_rejects_other_hosts() {
        assert_eq!(
            sanitize_artwork_url("  https://lh3.googleusercontent.com/cover  ").as_deref(),
            Some("https://lh3.googleusercontent.com/cover")
        );
        assert_eq!(
            sanitize_artwork_url("//yt3.ggpht.com/avatar.jpg").as_deref(),
            Some("https://yt3.ggpht.com/avatar.jpg")
        );
        assert_eq!(
            sanitize_artwork_url("https://i.ytimg.com/vi/abc/hqdefault.jpg").as_deref(),
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg")
        );
        assert_eq!(sanitize_artwork_url("https://example.com/a.jpg"), None);
        assert_eq!(
            sanitize_artwork_url("https://lh3.googleusercontent.com:8443/cover"),
            None
        );
        assert_eq!(
            sanitize_artwork_url("https://user:pass@i.ytimg.com/a.jpg"),
            None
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
        for recovering in [false, true] {
            for unload_webview_in_tray in [false, true] {
                for window_parked_in_tray in [false, true] {
                    assert!(!super::should_prevent_exit_on_window_close(
                        true,
                        recovering,
                        unload_webview_in_tray,
                        window_parked_in_tray,
                    ));
                    let expected_non_quit =
                        recovering || unload_webview_in_tray || window_parked_in_tray;
                    assert_eq!(
                        super::should_prevent_exit_on_window_close(
                            false,
                            recovering,
                            unload_webview_in_tray,
                            window_parked_in_tray,
                        ),
                        expected_non_quit
                    );
                }
            }
        }

        // Explicitly verify crash-loop parked tray state with unload_webview_in_tray = false
        assert!(super::should_prevent_exit_on_window_close(
            false, false, false, true
        ));
        assert!(!super::should_prevent_exit_on_window_close(
            true, false, false, true
        ));
    }

    #[test]
    fn select_prefetch_candidate_triggers_in_eof_window_and_skips_shuffle_or_repeat_one() {
        let queue = vec![make_track(1), make_track(2), make_track(3)];
        let mut ps = PlayerStateSnapshot {
            current_track: Some(queue[0].clone()),
            is_playing: true,
            is_buffering: false,
            position_secs: 185.0,
            duration_secs: 200.0,
            repeat_mode: "off".into(),
            shuffle: false,
            queue: queue.clone(),
            queue_index: 0,
            ..Default::default()
        };

        // 15s remaining on a 200s track with next track in queue -> prefetch next track
        assert_eq!(
            select_prefetch_candidate(&ps, 185.0, 200.0).as_deref(),
            Some("vid_0002")
        );
        // Boundary checks: 18s and 1s remaining inclusive
        assert_eq!(
            select_prefetch_candidate(&ps, 182.0, 200.0).as_deref(),
            Some("vid_0002")
        );
        assert_eq!(
            select_prefetch_candidate(&ps, 199.0, 200.0).as_deref(),
            Some("vid_0002")
        );

        // > 18s remaining or < 1s remaining -> None
        assert_eq!(select_prefetch_candidate(&ps, 181.9, 200.0), None);
        assert_eq!(select_prefetch_candidate(&ps, 199.1, 200.0), None);

        // Short track (<= 25s) or non-finite -> None
        assert_eq!(select_prefetch_candidate(&ps, 15.0, 25.0), None);
        assert_eq!(select_prefetch_candidate(&ps, 10.0, 20.0), None);
        assert_eq!(select_prefetch_candidate(&ps, f64::NAN, 200.0), None);
        assert_eq!(select_prefetch_candidate(&ps, 185.0, f64::INFINITY), None);

        // Paused, buffering, shuffle, or repeat_mode == "one" -> None
        ps.is_playing = false;
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);
        ps.is_playing = true;
        ps.is_buffering = true;
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);
        ps.is_buffering = false;
        ps.shuffle = true;
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);
        ps.shuffle = false;
        ps.repeat_mode = "one".into();
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);

        // Last track with repeat_mode == "off" -> None; with "all" -> wraps to queue[0]
        ps.queue_index = 2;
        ps.current_track = Some(queue[2].clone());
        ps.repeat_mode = "off".into();
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);
        ps.repeat_mode = "all".into();
        assert_eq!(
            select_prefetch_candidate(&ps, 185.0, 200.0).as_deref(),
            Some("vid_0001")
        );

        // Same video_id as current track or invalid YouTube ID -> None
        let mut bad_next = make_track(4);
        bad_next.video_id = "../invalid".into();
        ps.queue = vec![queue[0].clone(), queue[0].clone(), bad_next];
        ps.queue_index = 0;
        ps.current_track = Some(queue[0].clone());
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);
        ps.queue_index = 1;
        assert_eq!(select_prefetch_candidate(&ps, 185.0, 200.0), None);
    }

    #[test]
    fn next_track_prefetch_state_deduplicates_and_rejects_mismatched_quality() {
        let mut state = NextTrackPrefetchState::default();
        assert!(state.should_start(
            1,
            "vid_0002",
            QualityPreference::High,
            CodecPreference::Opus
        ));

        // Same (generation, epoch, video_id) in-flight deduplicates
        let started_epoch = state
            .begin_attempt(
                1,
                "vid_0002",
                QualityPreference::High,
                CodecPreference::Opus,
            )
            .expect("initial attempt should start");
        assert_eq!(started_epoch, state.epoch);
        assert!(!state.should_start(
            1,
            "vid_0002",
            QualityPreference::High,
            CodecPreference::Opus
        ));
        // Different generation or video_id may start
        assert!(state.should_start(
            2,
            "vid_0002",
            QualityPreference::High,
            CodecPreference::Opus
        ));
        assert!(state.should_start(
            1,
            "vid_0003",
            QualityPreference::High,
            CodecPreference::Opus
        ));

        // Populate ready entry via finish_ready and clear in-flight
        let sample_stream = ResolvedAudioStream {
            info: AudioStreamInfo {
                itag: 251,
                codec: "opus".into(),
                bitrate_kbps: 160,
                sample_rate: 48_000,
                quality_label: "High (160 kbps)".into(),
                source: "ytm-visionos".into(),
            },
            url: "https://example.com/audio.webm".into(),
            content_length: 1024,
            mime_type: "audio/webm".into(),
            user_agent: None,
            duration_secs: 200.0,
            loudness_db: Some(-4.5),
        };
        assert!(state.finish_ready(
            1,
            started_epoch,
            PrefetchedTrack {
                video_id: "vid_0002".into(),
                quality_pref: QualityPreference::High,
                codec_pref: CodecPreference::Opus,
                chosen: sample_stream,
                available: Vec::new(),
                segments: vec![SponsorSegment {
                    uuid: "seg-1".into(),
                    category: "sponsor".into(),
                    start: 5.0,
                    end: 15.0,
                }],
                fetched_at: Instant::now(),
            }
        ));
        assert!(state.in_flight_key.is_none());

        // Matching unexpired ready suppresses duplicate prefetch, while mismatched quality does not
        assert!(!state.should_start(
            2,
            "vid_0002",
            QualityPreference::High,
            CodecPreference::Opus
        ));
        assert!(state.should_start(2, "vid_0002", QualityPreference::Low, CodecPreference::Opus));
        assert!(state.should_start(2, "vid_0002", QualityPreference::High, CodecPreference::Aac));

        // take_matching rejects mismatched quality/codec/video_id without consuming
        assert!(
            state
                .take_matching("vid_0002", QualityPreference::Low, CodecPreference::Opus)
                .is_none()
        );
        assert!(
            state
                .take_matching("vid_0002", QualityPreference::High, CodecPreference::Aac)
                .is_none()
        );
        assert!(
            state
                .take_matching("vid_9999", QualityPreference::High, CodecPreference::Opus)
                .is_none()
        );
        assert!(state.ready.is_some());

        // Matching take_matching returns entry and consumes ready
        let taken = state
            .take_matching("vid_0002", QualityPreference::High, CodecPreference::Opus)
            .expect("matching prefetched track");
        assert_eq!(taken.video_id, "vid_0002");
        assert_eq!(taken.chosen.loudness_db, Some(-4.5));
        assert_eq!(taken.segments.len(), 1);
        assert!(state.ready.is_none());

        // Expired ready is cleared and allows re-prefetch (when system uptime allows backdating Instant)
        if let Some(expired_at) =
            Instant::now().checked_sub(PREFETCH_STREAM_TTL + Duration::from_secs(1))
        {
            state.ready = Some(PrefetchedTrack {
                fetched_at: expired_at,
                ..taken
            });
            assert!(state.should_start(
                2,
                "vid_0002",
                QualityPreference::High,
                CodecPreference::Opus
            ));
            assert!(
                state
                    .take_matching("vid_0002", QualityPreference::High, CodecPreference::Opus)
                    .is_none()
            );
            assert!(state.ready.is_none());
        }

        // clear() bumps epoch and resets in_flight_key, suppressed_key, and ready
        let ep_before = state.epoch;
        state.in_flight_key = Some((3, ep_before, "vid_0005".into()));
        state.suppressed_key = Some((3, ep_before, "vid_0006".into()));
        state.clear();
        assert_eq!(state.epoch, ep_before.wrapping_add(1));
        assert!(state.in_flight_key.is_none());
        assert!(state.suppressed_key.is_none());
        assert!(state.ready.is_none());
    }

    fn sample_prefetched_track(video_id: &str, url: &str) -> PrefetchedTrack {
        PrefetchedTrack {
            video_id: video_id.into(),
            quality_pref: QualityPreference::High,
            codec_pref: CodecPreference::Opus,
            chosen: ResolvedAudioStream {
                info: AudioStreamInfo {
                    itag: 251,
                    codec: "opus".into(),
                    bitrate_kbps: 160,
                    sample_rate: 48_000,
                    quality_label: "High (160 kbps)".into(),
                    source: "ytm-visionos".into(),
                },
                url: url.into(),
                content_length: 1024,
                mime_type: "audio/webm".into(),
                user_agent: None,
                duration_secs: 200.0,
                loudness_db: Some(-4.5),
            },
            available: Vec::new(),
            segments: Vec::new(),
            fetched_at: Instant::now(),
        }
    }

    #[test]
    fn next_track_prefetch_state_epoch_prevents_stale_writes_and_aba_clear() {
        let mut state = NextTrackPrefetchState::default();
        let ep1 = state
            .begin_attempt(
                1,
                "vid_0002",
                QualityPreference::High,
                CodecPreference::Opus,
            )
            .expect("task 1 should start");
        assert_eq!(ep1, 0);

        // Simulate clear() (e.g. login/logout or yt_dlp config change) while task 1 is in-flight.
        state.clear();
        assert_eq!(state.epoch, 1);

        // Pre-clear task 1 cannot write ready or suppressed state after clear().
        assert!(!state.finish_ready(
            1,
            ep1,
            sample_prefetched_track("vid_0002", "https://example.com/stale.webm")
        ));
        assert!(state.ready.is_none());
        state.finish_suppressed(1, ep1, "vid_0002");
        assert!(state.suppressed_key.is_none());

        // Task 2 starts on the new epoch with the exact same (generation, video_id) (ABA scenario).
        let ep2 = state
            .begin_attempt(
                1,
                "vid_0002",
                QualityPreference::High,
                CodecPreference::Opus,
            )
            .expect("task 2 should start on new epoch");
        assert_eq!(ep2, 1);

        // Stale task 1 still cannot write ready, suppress, or clear task 2's in_flight_key on Drop.
        assert!(!state.finish_ready(
            1,
            ep1,
            sample_prefetched_track("vid_0002", "https://example.com/stale.webm")
        ));
        assert!(state.ready.is_none());
        state.finish_suppressed(1, ep1, "vid_0002");
        assert!(state.suppressed_key.is_none());
        state.clear_in_flight_if_matches(1, ep1, "vid_0002");
        assert_eq!(state.in_flight_key, Some((1, ep2, "vid_0002".into())));

        // Task 2 completes legitimately and writes the fresh ready stream.
        assert!(state.finish_ready(
            1,
            ep2,
            sample_prefetched_track("vid_0002", "https://example.com/fresh.webm")
        ));
        assert!(state.in_flight_key.is_none());
        assert_eq!(
            state.ready.as_ref().map(|r| r.chosen.url.as_str()),
            Some("https://example.com/fresh.webm")
        );

        // Dropping task 2's guard after finish_ready leaves ready intact.
        state.clear_in_flight_if_matches(1, ep2, "vid_0002");
        assert!(state.ready.is_some());
    }

    #[test]
    fn next_track_prefetch_state_finish_suppressed_deduplicates_until_clear_or_generation_change() {
        let mut state = NextTrackPrefetchState::default();

        // finish_suppressed without a matching active in-flight attempt is a no-op.
        state.finish_suppressed(1, 0, "vid_0002");
        assert!(state.suppressed_key.is_none());

        let ep1 = state
            .begin_attempt(
                1,
                "vid_0002",
                QualityPreference::High,
                CodecPreference::Opus,
            )
            .expect("initial attempt should start");

        // Mismatched video_id / generation / epoch cannot suppress the active attempt.
        state.finish_suppressed(1, ep1, "vid_9999");
        state.finish_suppressed(2, ep1, "vid_0002");
        state.finish_suppressed(1, ep1 + 1, "vid_0002");
        assert!(state.suppressed_key.is_none());
        assert_eq!(state.in_flight_key, Some((1, ep1, "vid_0002".into())));

        // Matching finish_suppressed clears in_flight_key and suppresses subsequent ticks (ExactHit & Err).
        state.finish_suppressed(1, ep1, "vid_0002");
        assert!(state.in_flight_key.is_none());
        assert_eq!(state.suppressed_key, Some((1, ep1, "vid_0002".into())));
        assert!(!state.should_start(
            1,
            "vid_0002",
            QualityPreference::High,
            CodecPreference::Opus
        ));
        assert!(
            state
                .begin_attempt(1, "vid_0002", QualityPreference::Low, CodecPreference::Aac)
                .is_none()
        );

        // Different video_id or newer playback generation is NOT suppressed.
        assert!(state.should_start(
            1,
            "vid_0003",
            QualityPreference::High,
            CodecPreference::Opus
        ));
        assert!(state.should_start(
            2,
            "vid_0002",
            QualityPreference::High,
            CodecPreference::Opus
        ));

        // clear() (e.g. cache disabled, cache cleared, auth/quality change) removes suppression.
        state.clear();
        assert!(state.suppressed_key.is_none());
        let ep2 = state
            .begin_attempt(
                1,
                "vid_0002",
                QualityPreference::High,
                CodecPreference::Opus,
            )
            .expect("attempt should start again after clear()");
        assert_eq!(ep2, ep1 + 1);
    }

    #[test]
    fn safe_smtc_duration_secs_clamps_and_rejects_non_finite() {
        assert_eq!(safe_smtc_duration_secs(f64::NAN), 0.0);
        assert_eq!(safe_smtc_duration_secs(f64::INFINITY), 0.0);
        assert_eq!(safe_smtc_duration_secs(f64::NEG_INFINITY), 0.0);
        assert_eq!(safe_smtc_duration_secs(-12.5), 0.0);
        assert_eq!(safe_smtc_duration_secs(42.5), 42.5);
        assert_eq!(safe_smtc_duration_secs(1e12), 86_400.0 * 365.0);

        // Must never panic when passed to Duration::from_secs_f64
        for input in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -5.0,
            1e20,
            123.4,
        ] {
            let dur = std::time::Duration::from_secs_f64(safe_smtc_duration_secs(input));
            assert!(dur.as_secs_f64().is_finite());
        }
    }

    #[test]
    fn ambient_video_cache_evicts_expired_entries_and_supports_explicit_removal() {
        let mut map = std::collections::HashMap::new();
        let t0 = Instant::now();
        let stream = crate::models::ResolvedVideoStream {
            url: "https://rr1.googlevideo.com/ambient.mp4".into(),
            content_length: 12345,
            mime_type: "video/mp4".into(),
            user_agent: None,
            duration_secs: 60.0,
            is_music_video: true,
        };
        map.insert("dQw4w9WgXcQ".to_string(), (t0, stream.clone()));

        // Fresh entry within TTL is returned and kept.
        assert!(
            super::get_ambient_video_at(&mut map, "dQw4w9WgXcQ", t0 + Duration::from_secs(60))
                .is_some()
        );
        assert!(map.contains_key("dQw4w9WgXcQ"));

        // Entry at or past AMBIENT_VIDEO_TTL returns None and is evicted from the map.
        assert!(
            super::get_ambient_video_at(&mut map, "dQw4w9WgXcQ", t0 + super::AMBIENT_VIDEO_TTL)
                .is_none()
        );
        assert!(!map.contains_key("dQw4w9WgXcQ"));

        // Explicit removal clears an unexpired entry.
        map.insert("9bZkp7q19f0".to_string(), (t0, stream));
        assert!(super::remove_ambient_video_from_map(&mut map, "9bZkp7q19f0").is_some());
        assert!(map.is_empty());
        assert!(super::get_ambient_video_at(&mut map, "9bZkp7q19f0", t0).is_none());
    }

    #[test]
    fn fetch_cache_caches_home_shelves_and_clears() {
        let mut cache = FetchCache::default();
        assert!(cache.get_home().is_none());

        let shelves = vec![HomeShelf {
            title: "Quick picks".into(),
            subtitle: None,
            items: vec![make_shelf_item(1)],
            layout: None,
        }];
        cache.put_home(shelves);

        let hit = cache.get_home().expect("home shelves should be cached");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].title, "Quick picks");
        assert_eq!(hit[0].items.len(), 1);

        // invalidate_library preserves home cache
        cache.invalidate_library();
        assert!(cache.get_home().is_some());

        // clear() wipes home cache
        cache.clear();
        assert!(cache.get_home().is_none());
    }

    #[tokio::test]
    async fn superseded_async_config_write_does_not_overwrite_newer_persist_config() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicU64;

        let dir = std::env::temp_dir().join(format!(
            "bragi-state-config-seq-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let cfg_path = dir.join("bragi-settings.json");

        let seq_counter = Arc::new(AtomicU64::new(0));
        let mut stale_cfg = crate::config::AppConfig::default();
        stale_cfg.precise_volume.saved_volume = 11.0;

        let mut fresh_cfg = crate::config::AppConfig::default();
        fresh_cfg.precise_volume.saved_volume = 88.0;

        let stale_seq = seq_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let fresh_seq = seq_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;

        // Newer write completes first
        assert!(super::write_config_if_current(
            &fresh_cfg,
            &cfg_path,
            &seq_counter,
            fresh_seq
        ));

        // Superseded async task (stale_seq) runs afterwards and MUST NOT overwrite fresh_cfg
        let stale_path = cfg_path.clone();
        let stale_seq_ref = Arc::clone(&seq_counter);
        let stale_wrote = tokio::task::spawn_blocking(move || {
            super::write_config_if_current(&stale_cfg, &stale_path, &stale_seq_ref, stale_seq)
        })
        .await
        .expect("join stale config write");
        assert!(!stale_wrote);

        let loaded = crate::config::AppConfig::load_from_file(&cfg_path);
        assert_eq!(loaded.precise_volume.saved_volume, 88.0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stream_recovery_budget_allows_two_tiered_attempts_per_window_and_resets() {
        let mut budget = super::StreamRecoveryBudget::default();
        let t0 = Instant::now();

        let p1 = budget
            .try_claim("vidA", Some("innertube-visionos-legacy"), Some("OPUS"), t0)
            .expect("attempt 1 allowed");
        assert_eq!(p1.attempt_number, 1);
        assert_eq!(p1.deprioritized_sources, vec!["innertube-visionos-legacy"]);
        assert_eq!(p1.prefer_alternate_codec_from, None);

        let p2 = budget
            .try_claim(
                "vidA",
                Some("innertube-visionos"),
                Some("OPUS"),
                t0 + Duration::from_secs(10),
            )
            .expect("attempt 2 allowed");
        assert_eq!(p2.attempt_number, 2);
        assert_eq!(
            p2.deprioritized_sources,
            vec!["innertube-visionos-legacy", "innertube-visionos"]
        );
        assert_eq!(p2.prefer_alternate_codec_from.as_deref(), Some("OPUS"));

        // Attempt 3 within 60s window is blocked
        assert!(
            budget
                .try_claim(
                    "vidA",
                    Some("innertube-vr"),
                    Some("AAC"),
                    t0 + Duration::from_secs(20),
                )
                .is_none()
        );

        // After 60s cooldown, recovery resets cleanly (e.g., after long pause)
        let p_after = budget
            .try_claim(
                "vidA",
                Some("innertube-visionos-legacy"),
                Some("OPUS"),
                t0 + Duration::from_secs(61),
            )
            .expect("recovery allowed after cooldown");
        assert_eq!(p_after.attempt_number, 1);
        assert_eq!(
            p_after.deprioritized_sources,
            vec!["innertube-visionos-legacy"]
        );
        assert_eq!(p_after.prefer_alternate_codec_from, None);

        // Switching to a different track resets immediately
        let p_other = budget
            .try_claim(
                "vidB",
                Some("innertube-visionos"),
                Some("OPUS"),
                t0 + Duration::from_secs(62),
            )
            .expect("different track gets fresh budget");
        assert_eq!(p_other.attempt_number, 1);

        budget.reset();
        let p_reset = budget
            .try_claim(
                "vidB",
                Some("innertube-visionos"),
                Some("OPUS"),
                t0 + Duration::from_secs(63),
            )
            .expect("reset clears budget");
        assert_eq!(p_reset.attempt_number, 1);
    }
}
