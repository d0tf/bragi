use crate::config::atomic_write_file;
use crate::models::{AudioCacheStats, AudioStreamInfo, ResolvedAudioStream};
use crate::ytm::is_valid_youtube_id;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_SINGLE_TRACK_BYTES: u64 = 64 * 1024 * 1024;
const CACHE_DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CACHE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const INDEX_FILE_NAME: &str = "index.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedTrackMeta {
    video_id: String,
    file_name: String,
    mime_type: String,
    info: AudioStreamInfo,
    duration_secs: f64,
    size_bytes: u64,
    last_accessed_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedIndex {
    entries: HashMap<String, CachedTrackMeta>,
}

#[derive(Debug)]
struct CacheIndex {
    entries: HashMap<String, CachedTrackMeta>,
    max_bytes: u64,
    last_tick: u64,
}

impl CacheIndex {
    fn total_bytes(&self) -> u64 {
        self.entries
            .values()
            .fold(0u64, |acc, e| acc.saturating_add(e.size_bytes))
    }

    fn next_timestamp(&mut self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let ts = now.max(self.last_tick.saturating_add(1));
        self.last_tick = ts;
        ts
    }
}

struct AudioCacheInner {
    cache_dir: PathBuf,
    index: Mutex<CacheIndex>,
    in_flight: Mutex<HashSet<String>>,
    http: OnceLock<reqwest::Client>,
}

/// Pure-Rust bounded offline audio cache backed by `%APPDATA%\com.bragi.desktop\audio-cache\`.
#[derive(Clone)]
pub struct AudioCache {
    inner: Arc<AudioCacheInner>,
}

/// Single-flight guard that removes `video_id` from `in_flight` on drop.
pub struct DownloadGuard {
    inner: Arc<AudioCacheInner>,
    video_id: String,
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        self.inner.in_flight.lock().remove(&self.video_id);
    }
}

fn safe_extension_for_mime(mime_type: &str) -> &'static str {
    if mime_type.to_ascii_lowercase().contains("webm") {
        "webm"
    } else {
        "m4a"
    }
}

fn is_safe_cache_file_name(video_id: &str, file_name: &str) -> bool {
    if !is_valid_youtube_id(video_id) {
        return false;
    }
    file_name == format!("{video_id}.webm") || file_name == format!("{video_id}.m4a")
}

fn save_index(cache_dir: &Path, index: &CacheIndex) {
    let persisted = PersistedIndex {
        entries: index.entries.clone(),
    };
    let index_path = cache_dir.join(INDEX_FILE_NAME);
    match serde_json::to_vec_pretty(&persisted) {
        Ok(bytes) => {
            if let Err(err) = atomic_write_file(&index_path, &bytes) {
                tracing::warn!("Failed to persist audio cache index: {err}");
            }
        }
        Err(err) => {
            tracing::warn!("Failed to serialize audio cache index: {err}");
        }
    }
}

fn evict_to_budget(cache_dir: &Path, index: &mut CacheIndex, protected_id: Option<&str>) -> bool {
    let mut mutated = false;
    while index.total_bytes() > index.max_bytes {
        let victim_id = index
            .entries
            .iter()
            .filter(|(k, _)| protected_id.is_none_or(|p| k.as_str() != p))
            .min_by(|(ka, a), (kb, b)| {
                a.last_accessed_unix
                    .cmp(&b.last_accessed_unix)
                    .then_with(|| ka.cmp(kb))
            })
            .map(|(k, _)| k.clone())
            .or_else(|| {
                // Only evict the just-inserted entry if it alone exceeds `max_bytes`.
                protected_id
                    .filter(|p| index.entries.contains_key(*p))
                    .map(str::to_string)
            });

        let Some(victim_key) = victim_id else {
            break;
        };
        if let Some(removed) = index.entries.remove(&victim_key) {
            mutated = true;
            if is_safe_cache_file_name(&removed.video_id, &removed.file_name) {
                let _ = std::fs::remove_file(cache_dir.join(&removed.file_name));
            }
        } else {
            break;
        }
    }
    mutated
}

impl AudioCache {
    pub fn new(cache_dir: PathBuf, max_bytes: u64) -> Self {
        let index_path = cache_dir.join(INDEX_FILE_NAME);
        let mut dirty = false;
        let mut valid_entries = HashMap::new();
        let mut max_seen_ts = 0u64;

        if let Ok(raw) = std::fs::read_to_string(&index_path) {
            match serde_json::from_str::<PersistedIndex>(&raw) {
                Ok(persisted) => {
                    for (key, mut meta) in persisted.entries {
                        if key != meta.video_id
                            || !is_safe_cache_file_name(&meta.video_id, &meta.file_name)
                        {
                            dirty = true;
                            continue;
                        }
                        let file_path = cache_dir.join(&meta.file_name);
                        match std::fs::metadata(&file_path) {
                            Ok(fs_meta) if fs_meta.is_file() && fs_meta.len() > 0 => {
                                if meta.size_bytes != fs_meta.len() {
                                    meta.size_bytes = fs_meta.len();
                                    dirty = true;
                                }
                                max_seen_ts = max_seen_ts.max(meta.last_accessed_unix);
                                valid_entries.insert(key, meta);
                            }
                            _ => {
                                dirty = true;
                            }
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!("Ignoring corrupt audio cache index: {err}");
                    dirty = true;
                }
            }
        }

        let mut index = CacheIndex {
            entries: valid_entries,
            max_bytes,
            last_tick: max_seen_ts,
        };
        if evict_to_budget(&cache_dir, &mut index, None) {
            dirty = true;
        }
        if dirty {
            save_index(&cache_dir, &index);
        }

        Self {
            inner: Arc::new(AudioCacheInner {
                cache_dir,
                index: Mutex::new(index),
                in_flight: Mutex::new(HashSet::new()),
                http: OnceLock::new(),
            }),
        }
    }

    pub fn get(&self, video_id: &str) -> Option<(PathBuf, ResolvedAudioStream)> {
        if !is_valid_youtube_id(video_id) {
            return None;
        }

        let mut index = self.inner.index.lock();
        let file_name = index.entries.get(video_id)?.file_name.clone();
        if !is_safe_cache_file_name(video_id, &file_name) {
            index.entries.remove(video_id);
            save_index(&self.inner.cache_dir, &index);
            return None;
        }

        let path = self.inner.cache_dir.join(&file_name);
        let file_len = match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => meta.len(),
            _ => {
                // Self-heal missing or zero-length backing files.
                index.entries.remove(video_id);
                save_index(&self.inner.cache_dir, &index);
                return None;
            }
        };

        let next_ts = index.next_timestamp();
        let entry = index.entries.get_mut(video_id)?;
        entry.last_accessed_unix = next_ts;
        entry.size_bytes = file_len;

        let mut info = entry.info.clone();
        info.source = "cache".into();
        let resolved = ResolvedAudioStream {
            info,
            url: String::new(),
            content_length: file_len,
            mime_type: entry.mime_type.clone(),
            user_agent: None,
            duration_secs: entry.duration_secs,
        };

        save_index(&self.inner.cache_dir, &index);
        Some((path, resolved))
    }

    pub fn put_bytes(
        &self,
        video_id: &str,
        stream: &ResolvedAudioStream,
        bytes: &[u8],
    ) -> io::Result<()> {
        if !is_valid_youtube_id(video_id) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Invalid YouTube video ID",
            ));
        }
        if bytes.is_empty() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Audio payload is empty",
            ));
        }
        let byte_len = bytes.len() as u64;
        if byte_len > MAX_SINGLE_TRACK_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Audio payload exceeds single-track cache limit",
            ));
        }

        let ext = safe_extension_for_mime(&stream.mime_type);
        let file_name = format!("{video_id}.{ext}");
        let target_path = self.inner.cache_dir.join(&file_name);

        atomic_write_file(&target_path, bytes)?;

        let mut index = self.inner.index.lock();
        if let Some(prev) = index.entries.get(video_id) {
            if prev.file_name != file_name
                && is_safe_cache_file_name(&prev.video_id, &prev.file_name)
            {
                let _ = std::fs::remove_file(self.inner.cache_dir.join(&prev.file_name));
            }
        }

        let ts = index.next_timestamp();
        index.entries.insert(
            video_id.to_string(),
            CachedTrackMeta {
                video_id: video_id.to_string(),
                file_name,
                mime_type: stream.mime_type.clone(),
                info: stream.info.clone(),
                duration_secs: stream.duration_secs,
                size_bytes: byte_len,
                last_accessed_unix: ts,
            },
        );

        evict_to_budget(&self.inner.cache_dir, &mut index, Some(video_id));
        save_index(&self.inner.cache_dir, &index);
        Ok(())
    }

    pub fn set_max_bytes(&self, max_bytes: u64) {
        let mut index = self.inner.index.lock();
        index.max_bytes = max_bytes;
        evict_to_budget(&self.inner.cache_dir, &mut index, None);
        save_index(&self.inner.cache_dir, &index);
    }

    pub fn stats(&self) -> AudioCacheStats {
        let index = self.inner.index.lock();
        AudioCacheStats {
            entry_count: index.entries.len(),
            total_bytes: index.total_bytes(),
            max_bytes: index.max_bytes,
            cache_dir: self.inner.cache_dir.to_string_lossy().into_owned(),
        }
    }

    pub fn clear(&self) -> AudioCacheStats {
        let mut index = self.inner.index.lock();
        for entry in index.entries.values() {
            if is_safe_cache_file_name(&entry.video_id, &entry.file_name) {
                let _ = std::fs::remove_file(self.inner.cache_dir.join(&entry.file_name));
            }
        }
        // Also remove any orphaned cached audio files left directly inside cache_dir.
        if let Ok(read_dir) = std::fs::read_dir(&self.inner.cache_dir) {
            for item in read_dir.flatten() {
                let path = item.path();
                if path.is_file() {
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase);
                    if matches!(ext.as_deref(), Some("webm" | "m4a")) {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
        index.entries.clear();
        save_index(&self.inner.cache_dir, &index);
        AudioCacheStats {
            entry_count: 0,
            total_bytes: 0,
            max_bytes: index.max_bytes,
            cache_dir: self.inner.cache_dir.to_string_lossy().into_owned(),
        }
    }

    pub fn try_begin_download(&self, video_id: &str) -> Option<DownloadGuard> {
        if !is_valid_youtube_id(video_id) {
            return None;
        }
        let mut in_flight = self.inner.in_flight.lock();
        if in_flight.insert(video_id.to_string()) {
            Some(DownloadGuard {
                inner: Arc::clone(&self.inner),
                video_id: video_id.to_string(),
            })
        } else {
            None
        }
    }

    fn download_client(&self) -> Option<&reqwest::Client> {
        if let Some(client) = self.inner.http.get() {
            return Some(client);
        }
        let built = reqwest::Client::builder()
            .connect_timeout(CACHE_DOWNLOAD_CONNECT_TIMEOUT)
            .timeout(CACHE_DOWNLOAD_TIMEOUT)
            .build()
            .ok()?;
        let _ = self.inner.http.set(built);
        self.inner.http.get()
    }

    pub async fn download_and_store(&self, video_id: String, stream: ResolvedAudioStream) {
        if !is_valid_youtube_id(&video_id) || stream.url.is_empty() {
            return;
        }
        let max_budget = self.inner.index.lock().max_bytes;
        let max_allowed = MAX_SINGLE_TRACK_BYTES.min(max_budget);
        if stream.content_length > max_allowed {
            tracing::debug!(
                "Skipping audio cache download for {video_id}: content_length {} exceeds limit {max_allowed}",
                stream.content_length
            );
            return;
        }

        let Some(client) = self.download_client() else {
            tracing::debug!(
                "Skipping audio cache download for {video_id}: HTTP client build failed"
            );
            return;
        };

        let mut req = client.get(&stream.url);
        if let Some(ref ua) = stream.user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua.as_str());
        }

        let mut resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                tracing::debug!("Audio cache download request failed for {video_id}: {err}");
                return;
            }
        };

        if !resp.status().is_success() {
            tracing::debug!(
                "Audio cache download HTTP {} for {video_id}",
                resp.status().as_u16()
            );
            return;
        }

        if let Some(cl) = resp.content_length() {
            if cl > max_allowed {
                tracing::debug!(
                    "Skipping audio cache download for {video_id}: response length {cl} exceeds limit {max_allowed}"
                );
                return;
            }
        }

        let initial_cap = resp
            .content_length()
            .unwrap_or(stream.content_length)
            .min(max_allowed) as usize;
        let mut buf = Vec::with_capacity(initial_cap);

        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if (buf.len() as u64).saturating_add(chunk.len() as u64) > max_allowed {
                        tracing::debug!(
                            "Aborting audio cache download for {video_id}: exceeded limit {max_allowed}"
                        );
                        return;
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::debug!("Audio cache stream read failed for {video_id}: {err}");
                    return;
                }
            }
        }

        if buf.is_empty() {
            return;
        }

        if let Err(err) = self.put_bytes(&video_id, &stream, &buf) {
            tracing::debug!("Failed to store cached audio for {video_id}: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AudioCache;
    use crate::models::{AudioStreamInfo, ResolvedAudioStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "bragi-audio-cache-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp audio cache dir");
        dir
    }

    fn sample_stream(mime_type: &str, codec: &str) -> ResolvedAudioStream {
        ResolvedAudioStream {
            info: AudioStreamInfo {
                itag: 251,
                codec: codec.into(),
                bitrate_kbps: 160,
                sample_rate: 48_000,
                quality_label: "High · 160 kbps".into(),
                source: "rustypipe".into(),
            },
            url: "https://example.invalid/audio".into(),
            content_length: 0,
            mime_type: mime_type.into(),
            user_agent: Some("BragiTest/1.0".into()),
            duration_secs: 213.5,
        }
    }

    #[test]
    fn cache_stores_and_retrieves_valid_track_and_rejects_invalid_video_id() {
        let dir = make_temp_dir("store-retrieve");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);

        let webm_stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        let payload = vec![0x42u8; 2048];
        cache
            .put_bytes("dQw4w9WgXcQ", &webm_stream, &payload)
            .expect("store valid webm track");

        let (path, resolved) = cache.get("dQw4w9WgXcQ").expect("cache hit");
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("dQw4w9WgXcQ.webm")
        );
        assert_eq!(std::fs::read(&path).expect("read cached bytes"), payload);
        assert_eq!(resolved.info.source, "cache");
        assert_eq!(resolved.info.codec, "Opus");
        assert_eq!(resolved.info.bitrate_kbps, 160);
        assert_eq!(resolved.content_length, 2048);
        assert!(resolved.url.is_empty());

        // Non-webm mime maps strictly to .m4a
        let aac_stream = sample_stream("audio/mp4; codecs=\"mp4a.40.2\"", "AAC");
        cache
            .put_bytes("9bZkp7q19f0", &aac_stream, &[1, 2, 3, 4])
            .expect("store valid m4a track");
        let (m4a_path, _) = cache.get("9bZkp7q19f0").expect("m4a cache hit");
        assert_eq!(
            m4a_path.file_name().and_then(|n| n.to_str()),
            Some("9bZkp7q19f0.m4a")
        );

        // Invalid / path-traversal video IDs are rejected
        assert!(cache.put_bytes("../evil", &webm_stream, &payload).is_err());
        assert!(cache.put_bytes("a/b", &webm_stream, &payload).is_err());
        assert!(cache.put_bytes("", &webm_stream, &payload).is_err());
        assert!(cache.get("../evil").is_none());
        assert!(cache.try_begin_download("../evil").is_none());

        // Reloading from disk preserves index entries
        let reloaded = AudioCache::new(dir.clone(), 1024 * 1024);
        assert_eq!(reloaded.stats().entry_count, 2);
        assert!(reloaded.get("dQw4w9WgXcQ").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_evicts_least_recently_used_entries_when_over_budget() {
        let dir = make_temp_dir("lru-eviction");
        // Budget fits exactly 2 x 1000-byte tracks
        let cache = AudioCache::new(dir.clone(), 2000);
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");

        cache
            .put_bytes("track_aaaaa", &stream, &vec![1u8; 1000])
            .expect("put A");
        cache
            .put_bytes("track_bbbbb", &stream, &vec![2u8; 1000])
            .expect("put B");

        // Touch A so B becomes least recently used
        assert!(cache.get("track_aaaaa").is_some());

        // Inserting C (1000 bytes) must evict B while preserving A and C
        cache
            .put_bytes("track_ccccc", &stream, &vec![3u8; 1000])
            .expect("put C");

        let stats = cache.stats();
        assert_eq!(stats.entry_count, 2);
        assert_eq!(stats.total_bytes, 2000);
        assert!(cache.get("track_bbbbb").is_none());
        assert!(!dir.join("track_bbbbb.webm").exists());
        assert!(cache.get("track_aaaaa").is_some());
        assert!(cache.get("track_ccccc").is_some());

        // Shrinking budget via set_max_bytes evicts down to the new cap immediately
        cache.set_max_bytes(1000);
        let shrunk = cache.stats();
        assert_eq!(shrunk.entry_count, 1);
        assert_eq!(shrunk.total_bytes, 1000);
        assert!(cache.get("track_aaaaa").is_none());
        assert!(cache.get("track_ccccc").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_self_heals_when_backing_file_is_deleted_externally() {
        let dir = make_temp_dir("self-heal");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");

        cache
            .put_bytes("dQw4w9WgXcQ", &stream, &[9u8; 512])
            .expect("put track");
        assert_eq!(cache.stats().entry_count, 1);

        // Delete backing audio file externally
        std::fs::remove_file(dir.join("dQw4w9WgXcQ.webm")).expect("delete backing file");

        // `get()` must detect the missing file, return None, and purge the stale index entry
        assert!(cache.get("dQw4w9WgXcQ").is_none());
        let stats = cache.stats();
        assert_eq!(stats.entry_count, 0);
        assert_eq!(stats.total_bytes, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_clear_removes_files_and_resets_stats() {
        let dir = make_temp_dir("clear");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let webm = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        let m4a = sample_stream("audio/mp4; codecs=\"mp4a.40.2\"", "AAC");

        cache
            .put_bytes("dQw4w9WgXcQ", &webm, &[1u8; 1024])
            .expect("put webm");
        cache
            .put_bytes("9bZkp7q19f0", &m4a, &[2u8; 512])
            .expect("put m4a");
        assert_eq!(cache.stats().entry_count, 2);
        assert_eq!(cache.stats().total_bytes, 1536);

        let cleared = cache.clear();
        assert_eq!(cleared.entry_count, 0);
        assert_eq!(cleared.total_bytes, 0);
        assert_eq!(cleared.max_bytes, 1024 * 1024);
        assert!(!dir.join("dQw4w9WgXcQ.webm").exists());
        assert!(!dir.join("9bZkp7q19f0.m4a").exists());
        assert!(cache.get("dQw4w9WgXcQ").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_flight_guard_blocks_duplicate_concurrent_downloads_until_dropped() {
        let dir = make_temp_dir("single-flight");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);

        let guard = cache
            .try_begin_download("dQw4w9WgXcQ")
            .expect("first download guard acquired");
        assert!(
            cache.try_begin_download("dQw4w9WgXcQ").is_none(),
            "duplicate concurrent download for same video_id must be blocked"
        );
        // Different video_id can still download concurrently
        let other_guard = cache
            .try_begin_download("9bZkp7q19f0")
            .expect("distinct video_id guard acquired");

        drop(guard);
        let reacquired = cache
            .try_begin_download("dQw4w9WgXcQ")
            .expect("video_id released after guard drop");
        drop(reacquired);
        drop(other_guard);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
