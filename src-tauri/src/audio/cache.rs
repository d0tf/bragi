use crate::config::{CodecPreference, QualityChangerConfig, QualityPreference, atomic_write_file};
use crate::models::{AudioCacheStats, AudioStreamInfo, ResolvedAudioStream};
use crate::ytm::is_valid_youtube_id;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_SINGLE_TRACK_BYTES: u64 = 64 * 1024 * 1024;
const CACHE_DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CACHE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const INDEX_FILE_NAME: &str = "index.json";
const INDEX_FLUSH_DEBOUNCE: Duration = Duration::from_millis(500);
static CACHE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedTrackMeta {
    video_id: String,
    file_name: String,
    mime_type: String,
    info: AudioStreamInfo,
    duration_secs: f64,
    size_bytes: u64,
    last_accessed_unix: u64,
    #[serde(default)]
    preference: Option<QualityPreference>,
    #[serde(default)]
    codec_preference: Option<CodecPreference>,
    #[serde(default)]
    loudness_db: Option<f32>,
}

#[derive(Debug)]
pub enum CacheLookup {
    ExactHit(PathBuf, ResolvedAudioStream),
    StaleQualityHit(PathBuf, ResolvedAudioStream),
    Miss,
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
    clear_epoch: AtomicU64,
    enabled: AtomicBool,
    index_save_seq: AtomicU64,
    index_dirty: AtomicBool,
    index_io_lock: Mutex<()>,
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

fn is_allowed_audio_content_type(content_type: &str) -> bool {
    let normalized = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if normalized.is_empty() {
        return true;
    }
    if normalized.starts_with("text/")
        || normalized.starts_with("image/")
        || normalized == "application/json"
        || normalized == "application/xml"
    {
        return false;
    }
    normalized.starts_with("audio/")
        || normalized == "video/webm"
        || normalized == "video/mp4"
        || normalized == "application/octet-stream"
}

fn min_header_bytes_for_ext(ext: &str) -> Result<usize, &'static str> {
    match ext {
        "webm" => Ok(4),
        "m4a" => Ok(12),
        _ => Err("Unsupported audio cache container extension"),
    }
}

fn validate_container_header(bytes: &[u8], ext: &str) -> Result<(), &'static str> {
    match ext {
        "webm" => {
            if bytes.len() < 4 || bytes[0..4] != [0x1A, 0x45, 0xDF, 0xA3] {
                return Err("Invalid WebM/EBML container header");
            }
        }
        "m4a" => {
            if bytes.len() < 12 || !matches!(&bytes[4..8], b"ftyp" | b"styp" | b"moov" | b"mdat") {
                return Err("Invalid MP4/M4A container header");
            }
        }
        _ => return Err("Unsupported audio cache container extension"),
    }
    Ok(())
}

#[cfg(test)]
fn validate_downloaded_payload(
    content_type: Option<&str>,
    expected_len: Option<u64>,
    bytes: &[u8],
    ext: &str,
) -> Result<(), &'static str> {
    if bytes.is_empty() {
        return Err("Audio payload is empty");
    }

    if let Some(ct) = content_type {
        if !is_allowed_audio_content_type(ct) {
            return Err("Unexpected non-audio Content-Type");
        }
    }

    if let Some(expected) = expected_len {
        if expected > 0 && bytes.len() as u64 != expected {
            return Err("Downloaded payload length does not match expected Content-Length");
        }
    }

    validate_container_header(bytes, ext)
}

fn matches_quality_prefs(meta: &CachedTrackMeta, quality: &QualityChangerConfig) -> bool {
    let pref_matches = match &meta.preference {
        Some(p) => *p == quality.preference,
        None => quality.preference == QualityPreference::Auto,
    };
    if !pref_matches {
        return false;
    }

    match quality.codec_preference {
        CodecPreference::Auto => true,
        CodecPreference::Opus => {
            meta.codec_preference == Some(CodecPreference::Opus)
                || meta.info.codec.to_ascii_lowercase().contains("opus")
        }
        CodecPreference::Aac => {
            meta.codec_preference == Some(CodecPreference::Aac)
                || meta.info.codec.to_ascii_lowercase().contains("aac")
                || meta.info.codec.to_ascii_lowercase().contains("mp4a")
        }
    }
}

fn build_cached_resolved_stream(meta: &CachedTrackMeta, file_len: u64) -> ResolvedAudioStream {
    let mut info = meta.info.clone();
    info.source = "cache".into();
    ResolvedAudioStream {
        info,
        url: String::new(),
        content_length: file_len,
        mime_type: meta.mime_type.clone(),
        user_agent: None,
        duration_secs: meta.duration_secs,
        loudness_db: meta.loudness_db,
    }
}

fn write_persisted_index(cache_dir: &Path, persisted: &PersistedIndex) -> bool {
    let index_path = cache_dir.join(INDEX_FILE_NAME);
    match serde_json::to_vec_pretty(persisted) {
        Ok(bytes) => {
            if let Err(err) = atomic_write_file(&index_path, &bytes) {
                tracing::warn!("Failed to persist audio cache index: {err}");
                false
            } else {
                true
            }
        }
        Err(err) => {
            tracing::warn!("Failed to serialize audio cache index: {err}");
            false
        }
    }
}

fn save_index(cache_dir: &Path, index: &CacheIndex) {
    let persisted = PersistedIndex {
        entries: index.entries.clone(),
    };
    let _ = write_persisted_index(cache_dir, &persisted);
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

        // Sweep unindexed orphaned `.webm`, `.m4a`, and `.tmp` files left behind on disk
        // (e.g., from Windows sharing violations during prior eviction/clear or aborted writes).
        let referenced_files: HashSet<String> = index
            .entries
            .values()
            .map(|e| e.file_name.clone())
            .collect();
        if let Ok(read_dir) = std::fs::read_dir(&cache_dir) {
            for item in read_dir.flatten() {
                let path = item.path();
                if !path.is_file() {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if referenced_files.contains(file_name) {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                if matches!(ext.as_deref(), Some("webm" | "m4a" | "tmp")) {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }

        Self {
            inner: Arc::new(AudioCacheInner {
                cache_dir,
                index: Mutex::new(index),
                in_flight: Mutex::new(HashSet::new()),
                http: OnceLock::new(),
                clear_epoch: AtomicU64::new(0),
                enabled: AtomicBool::new(true),
                index_save_seq: AtomicU64::new(0),
                index_dirty: AtomicBool::new(false),
                index_io_lock: Mutex::new(()),
            }),
        }
    }

    fn snapshot_for_sync_save(&self, index: &CacheIndex) -> (u64, PersistedIndex) {
        let seq = self.inner.index_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
        (
            seq,
            PersistedIndex {
                entries: index.entries.clone(),
            },
        )
    }

    fn write_snapshot_sync(&self, seq: u64, persisted: &PersistedIndex) {
        let _io_guard = self.inner.index_io_lock.lock();
        if self.inner.index_save_seq.load(Ordering::SeqCst) == seq
            && write_persisted_index(&self.inner.cache_dir, persisted)
            && self.inner.index_save_seq.load(Ordering::SeqCst) == seq
        {
            self.inner.index_dirty.store(false, Ordering::Release);
        }
    }

    fn schedule_index_flush(&self) {
        let debounce_seq = self.inner.index_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.index_dirty.store(true, Ordering::Release);

        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            let (write_seq, persisted) = {
                let index = self.inner.index.lock();
                if self.inner.index_save_seq.load(Ordering::SeqCst) != debounce_seq
                    || !self.inner.index_dirty.load(Ordering::Acquire)
                {
                    return;
                }
                self.snapshot_for_sync_save(&index)
            };
            self.write_snapshot_sync(write_seq, &persisted);
            return;
        };

        let inner = Arc::clone(&self.inner);
        rt.spawn(async move {
            tokio::time::sleep(INDEX_FLUSH_DEBOUNCE).await;
            if inner.index_save_seq.load(Ordering::SeqCst) != debounce_seq {
                return;
            }
            let (write_seq, persisted) = {
                let index = inner.index.lock();
                if inner.index_save_seq.load(Ordering::SeqCst) != debounce_seq
                    || !inner.index_dirty.load(Ordering::Acquire)
                {
                    return;
                }
                let write_seq = inner.index_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
                (
                    write_seq,
                    PersistedIndex {
                        entries: index.entries.clone(),
                    },
                )
            };
            let _ = tokio::task::spawn_blocking(move || {
                let _io_guard = inner.index_io_lock.lock();
                if inner.index_save_seq.load(Ordering::SeqCst) == write_seq
                    && write_persisted_index(&inner.cache_dir, &persisted)
                    && inner.index_save_seq.load(Ordering::SeqCst) == write_seq
                {
                    inner.index_dirty.store(false, Ordering::Release);
                }
            })
            .await;
        });
    }

    pub fn flush_index_if_dirty(&self) {
        if !self.inner.index_dirty.load(Ordering::Acquire) {
            return;
        }
        let (seq, persisted) = {
            let index = self.inner.index.lock();
            if !self.inner.index_dirty.load(Ordering::Acquire) {
                return;
            }
            self.snapshot_for_sync_save(&index)
        };
        let _io_guard = self.inner.index_io_lock.lock();
        if !self.inner.index_dirty.load(Ordering::Acquire) {
            return;
        }
        if self.inner.index_save_seq.load(Ordering::SeqCst) == seq
            && write_persisted_index(&self.inner.cache_dir, &persisted)
            && self.inner.index_save_seq.load(Ordering::SeqCst) == seq
        {
            self.inner.index_dirty.store(false, Ordering::Release);
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.inner.enabled.store(enabled, Ordering::SeqCst);
    }

    pub fn get(&self, video_id: &str) -> Option<(PathBuf, ResolvedAudioStream)> {
        if !is_valid_youtube_id(video_id) {
            return None;
        }

        let resolved_hit = {
            let mut index = self.inner.index.lock();
            let file_name = index.entries.get(video_id)?.file_name.clone();
            if !is_safe_cache_file_name(video_id, &file_name) {
                index.entries.remove(video_id);
                None
            } else {
                let path = self.inner.cache_dir.join(&file_name);
                match std::fs::metadata(&path) {
                    Ok(meta) if meta.is_file() && meta.len() > 0 => {
                        let file_len = meta.len();
                        let next_ts = index.next_timestamp();
                        let entry = index.entries.get_mut(video_id)?;
                        entry.last_accessed_unix = next_ts;
                        entry.size_bytes = file_len;
                        let resolved = build_cached_resolved_stream(entry, file_len);
                        Some((path, resolved))
                    }
                    _ => {
                        // Self-heal missing or zero-length backing files.
                        index.entries.remove(video_id);
                        None
                    }
                }
            }
        };

        self.schedule_index_flush();
        resolved_hit
    }

    pub fn get_for_quality(&self, video_id: &str, quality: &QualityChangerConfig) -> CacheLookup {
        if !is_valid_youtube_id(video_id) {
            return CacheLookup::Miss;
        }

        enum LookupStep {
            MissNoSave,
            MissDirty,
            ExactHit(PathBuf, ResolvedAudioStream),
            StaleHit(PathBuf, ResolvedAudioStream),
        }

        let step = {
            let mut index = self.inner.index.lock();
            let Some(file_name) = index.entries.get(video_id).map(|e| e.file_name.clone()) else {
                return CacheLookup::Miss;
            };
            if !is_safe_cache_file_name(video_id, &file_name) {
                index.entries.remove(video_id);
                LookupStep::MissDirty
            } else {
                let path = self.inner.cache_dir.join(&file_name);
                match std::fs::metadata(&path) {
                    Ok(meta) if meta.is_file() && meta.len() > 0 => {
                        let file_len = meta.len();
                        let is_exact = index
                            .entries
                            .get(video_id)
                            .is_some_and(|meta| matches_quality_prefs(meta, quality));
                        if is_exact {
                            let next_ts = index.next_timestamp();
                            if let Some(entry) = index.entries.get_mut(video_id) {
                                entry.last_accessed_unix = next_ts;
                                entry.size_bytes = file_len;
                                let resolved = build_cached_resolved_stream(entry, file_len);
                                LookupStep::ExactHit(path, resolved)
                            } else {
                                LookupStep::MissNoSave
                            }
                        } else if let Some(entry) = index.entries.get(video_id) {
                            let resolved = build_cached_resolved_stream(entry, file_len);
                            LookupStep::StaleHit(path, resolved)
                        } else {
                            LookupStep::MissNoSave
                        }
                    }
                    _ => {
                        // Self-heal missing or zero-length backing files.
                        index.entries.remove(video_id);
                        LookupStep::MissDirty
                    }
                }
            }
        };

        match step {
            LookupStep::MissNoSave => CacheLookup::Miss,
            LookupStep::MissDirty => {
                self.schedule_index_flush();
                CacheLookup::Miss
            }
            LookupStep::ExactHit(path, resolved) => {
                self.schedule_index_flush();
                CacheLookup::ExactHit(path, resolved)
            }
            LookupStep::StaleHit(path, resolved) => CacheLookup::StaleQualityHit(path, resolved),
        }
    }

    /// Read-only check whether an exact-quality non-empty cached file exists on disk.
    /// Does not update LRU timestamps or write `index.json`.
    pub fn has_exact_quality(&self, video_id: &str, quality: &QualityChangerConfig) -> bool {
        if !is_valid_youtube_id(video_id) {
            return false;
        }
        let file_name = {
            let index = self.inner.index.lock();
            let Some(meta) = index.entries.get(video_id) else {
                return false;
            };
            if !is_safe_cache_file_name(video_id, &meta.file_name)
                || !matches_quality_prefs(meta, quality)
            {
                return false;
            }
            meta.file_name.clone()
        };
        let path = self.inner.cache_dir.join(&file_name);
        matches!(std::fs::metadata(&path), Ok(meta) if meta.is_file() && meta.len() > 0)
    }

    pub fn put_bytes(
        &self,
        video_id: &str,
        stream: &ResolvedAudioStream,
        bytes: &[u8],
    ) -> io::Result<()> {
        self.put_bytes_with_prefs(
            video_id,
            stream,
            bytes,
            QualityPreference::Auto,
            CodecPreference::Auto,
        )
    }

    pub fn put_bytes_with_prefs(
        &self,
        video_id: &str,
        stream: &ResolvedAudioStream,
        bytes: &[u8],
        preference: QualityPreference,
        codec_preference: CodecPreference,
    ) -> io::Result<()> {
        self.put_bytes_guarded(video_id, stream, bytes, preference, codec_preference, None)
            .map(|_| ())
    }

    fn put_bytes_guarded(
        &self,
        video_id: &str,
        stream: &ResolvedAudioStream,
        bytes: &[u8],
        preference: QualityPreference,
        codec_preference: CodecPreference,
        expected_epoch: Option<u64>,
    ) -> io::Result<bool> {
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

        if let Some(epoch) = expected_epoch {
            if !self.inner.enabled.load(Ordering::SeqCst)
                || self.inner.clear_epoch.load(Ordering::SeqCst) != epoch
            {
                return Ok(false);
            }
        }

        let ext = safe_extension_for_mime(&stream.mime_type);
        let file_name = format!("{video_id}.{ext}");
        let target_path = self.inner.cache_dir.join(&file_name);

        atomic_write_file(&target_path, bytes)?;

        let (save_seq, persisted) = {
            let mut index = self.inner.index.lock();
            if let Some(epoch) = expected_epoch {
                if !self.inner.enabled.load(Ordering::SeqCst)
                    || self.inner.clear_epoch.load(Ordering::SeqCst) != epoch
                {
                    let _ = std::fs::remove_file(&target_path);
                    return Ok(false);
                }
            }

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
                    preference: Some(preference),
                    codec_preference: Some(codec_preference),
                    loudness_db: stream.loudness_db,
                },
            );

            evict_to_budget(&self.inner.cache_dir, &mut index, Some(video_id));
            self.snapshot_for_sync_save(&index)
        };
        self.write_snapshot_sync(save_seq, &persisted);
        Ok(true)
    }

    pub fn remove(&self, video_id: &str) -> bool {
        if !is_valid_youtube_id(video_id) {
            return false;
        }
        let Some((save_seq, persisted)) = ({
            let mut index = self.inner.index.lock();
            let Some(removed) = index.entries.remove(video_id) else {
                return false;
            };
            if is_safe_cache_file_name(&removed.video_id, &removed.file_name) {
                let _ = std::fs::remove_file(self.inner.cache_dir.join(&removed.file_name));
            }
            Some(self.snapshot_for_sync_save(&index))
        }) else {
            return false;
        };
        self.write_snapshot_sync(save_seq, &persisted);
        true
    }

    pub fn set_max_bytes(&self, max_bytes: u64) {
        let (save_seq, persisted) = {
            let mut index = self.inner.index.lock();
            index.max_bytes = max_bytes;
            evict_to_budget(&self.inner.cache_dir, &mut index, None);
            self.snapshot_for_sync_save(&index)
        };
        self.write_snapshot_sync(save_seq, &persisted);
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
        let (save_seq, persisted, stats) = {
            let mut index = self.inner.index.lock();
            self.inner.clear_epoch.fetch_add(1, Ordering::SeqCst);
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
                        if matches!(ext.as_deref(), Some("webm" | "m4a" | "tmp")) {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
            }
            index.entries.clear();
            let (save_seq, persisted) = self.snapshot_for_sync_save(&index);
            let stats = AudioCacheStats {
                entry_count: 0,
                total_bytes: 0,
                max_bytes: index.max_bytes,
                cache_dir: self.inner.cache_dir.to_string_lossy().into_owned(),
            };
            (save_seq, persisted, stats)
        };
        self.write_snapshot_sync(save_seq, &persisted);
        stats
    }

    pub fn try_begin_download(&self, video_id: &str) -> Option<DownloadGuard> {
        if !is_valid_youtube_id(video_id) || !self.inner.enabled.load(Ordering::SeqCst) {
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
            .redirect(crate::ytm::build_safe_redirect_policy())
            .dns_resolver(Arc::new(crate::plugins::sponsorblock::PublicIpDnsResolver))
            .build()
            .ok()?;
        let _ = self.inner.http.set(built);
        self.inner.http.get()
    }

    pub async fn download_and_store(
        &self,
        video_id: String,
        stream: ResolvedAudioStream,
        preference: QualityPreference,
        codec_preference: CodecPreference,
    ) {
        if !self.inner.enabled.load(Ordering::SeqCst) {
            return;
        }
        let start_epoch = self.inner.clear_epoch.load(Ordering::SeqCst);

        if !is_valid_youtube_id(&video_id) || !crate::ytm::is_valid_https_stream_url(&stream.url) {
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

        let mut req = client
            .get(&stream.url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if let Some(ref ua) = stream.user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua.as_str());
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                tracing::debug!("Audio cache download request failed for {video_id}: {err}");
                return;
            }
        };

        self.download_and_store_from_response(
            &video_id,
            &stream,
            preference,
            codec_preference,
            start_epoch,
            max_allowed,
            resp,
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_and_store_from_response(
        &self,
        video_id: &str,
        stream: &ResolvedAudioStream,
        preference: QualityPreference,
        codec_preference: CodecPreference,
        start_epoch: u64,
        max_allowed: u64,
        mut resp: reqwest::Response,
    ) -> bool {
        if !is_valid_youtube_id(video_id) {
            return false;
        }
        if !resp.status().is_success() {
            tracing::debug!(
                "Audio cache download HTTP {} for {video_id}",
                resp.status().as_u16()
            );
            return false;
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if let Some(ref ct) = content_type {
            if !is_allowed_audio_content_type(ct) {
                tracing::debug!(
                    "Skipping audio cache download for {video_id}: unexpected Content-Type '{ct}'"
                );
                return false;
            }
        }

        let resp_content_len = resp.content_length();
        if let Some(cl) = resp_content_len {
            if cl > max_allowed {
                tracing::debug!(
                    "Skipping audio cache download for {video_id}: response length {cl} exceeds limit {max_allowed}"
                );
                return false;
            }
        }
        let expected_len = resp_content_len
            .or_else(|| (stream.content_length > 0).then_some(stream.content_length));

        let ext = safe_extension_for_mime(&stream.mime_type);
        let Ok(min_hdr) = min_header_bytes_for_ext(ext) else {
            return false;
        };

        enum StreamWriteMsg {
            Chunk(Vec<u8>),
            Finish,
        }

        let tmp_seq = CACHE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self
            .inner
            .cache_dir
            .join(format!(".{video_id}.{}.{tmp_seq}.tmp", std::process::id()));
        let tmp_for_writer = tmp_path.clone();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<StreamWriteMsg>(2);

        let writer_task = tokio::task::spawn_blocking(move || -> io::Result<bool> {
            if let Some(parent) = tmp_for_writer.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            let file = std::fs::File::create(&tmp_for_writer)?;
            let mut writer = BufWriter::with_capacity(64 * 1024, file);
            while let Some(msg) = rx.blocking_recv() {
                match msg {
                    StreamWriteMsg::Chunk(bytes) => {
                        if let Err(err) = writer.write_all(&bytes) {
                            drop(writer);
                            let _ = std::fs::remove_file(&tmp_for_writer);
                            return Err(err);
                        }
                    }
                    StreamWriteMsg::Finish => {
                        if let Err(err) = writer.flush() {
                            drop(writer);
                            let _ = std::fs::remove_file(&tmp_for_writer);
                            return Err(err);
                        }
                        let file = match writer.into_inner() {
                            Ok(f) => f,
                            Err(err) => {
                                let io_err = err.into_error();
                                let _ = std::fs::remove_file(&tmp_for_writer);
                                return Err(io_err);
                            }
                        };
                        if let Err(err) = file.sync_all() {
                            drop(file);
                            let _ = std::fs::remove_file(&tmp_for_writer);
                            return Err(err);
                        }
                        return Ok(true);
                    }
                }
            }
            drop(writer);
            let _ = std::fs::remove_file(&tmp_for_writer);
            Ok(false)
        });

        let mut total_bytes = 0u64;
        let mut header_buf = [0u8; 12];
        let mut header_len = 0usize;
        let mut header_validated = false;
        let mut aborted = false;

        loop {
            if !self.inner.enabled.load(Ordering::SeqCst)
                || self.inner.clear_epoch.load(Ordering::SeqCst) != start_epoch
            {
                aborted = true;
                break;
            }
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    if total_bytes.saturating_add(chunk.len() as u64) > max_allowed {
                        tracing::debug!(
                            "Aborting audio cache download for {video_id}: exceeded limit {max_allowed}"
                        );
                        aborted = true;
                        break;
                    }
                    if !header_validated {
                        let need = 12usize.saturating_sub(header_len);
                        let copy_len = need.min(chunk.len());
                        header_buf[header_len..header_len + copy_len]
                            .copy_from_slice(&chunk[..copy_len]);
                        header_len += copy_len;
                        if header_len >= min_hdr {
                            if let Err(reason) =
                                validate_container_header(&header_buf[..header_len], ext)
                            {
                                tracing::debug!(
                                    "Rejecting downloaded audio cache payload for {video_id}: {reason}"
                                );
                                aborted = true;
                                break;
                            }
                            header_validated = true;
                        }
                    }
                    total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                    if tx
                        .send(StreamWriteMsg::Chunk(chunk.to_vec()))
                        .await
                        .is_err()
                    {
                        aborted = true;
                        break;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::debug!("Audio cache stream read failed for {video_id}: {err}");
                    aborted = true;
                    break;
                }
            }
        }

        if !aborted {
            if total_bytes == 0 {
                tracing::debug!(
                    "Rejecting downloaded audio cache payload for {video_id}: Audio payload is empty"
                );
                aborted = true;
            } else if !header_validated {
                if let Err(reason) = validate_container_header(&header_buf[..header_len], ext) {
                    tracing::debug!(
                        "Rejecting downloaded audio cache payload for {video_id}: {reason}"
                    );
                    aborted = true;
                }
            } else if let Some(expected) = expected_len {
                if expected > 0 && total_bytes != expected {
                    tracing::debug!(
                        "Rejecting downloaded audio cache payload for {video_id}: Downloaded payload length does not match expected Content-Length"
                    );
                    aborted = true;
                }
            }
        }

        if aborted {
            drop(tx);
            let _ = writer_task.await;
            let _ = std::fs::remove_file(&tmp_path);
            return false;
        }

        if tx.send(StreamWriteMsg::Finish).await.is_err() {
            drop(tx);
            let _ = writer_task.await;
            let _ = std::fs::remove_file(&tmp_path);
            return false;
        }
        drop(tx);
        match writer_task.await {
            Ok(Ok(true)) => {}
            _ => {
                let _ = std::fs::remove_file(&tmp_path);
                return false;
            }
        }

        let inner = Arc::clone(&self.inner);
        let vid = video_id.to_string();
        let stream_cloned = stream.clone();
        let tmp_commit = tmp_path.clone();
        let commit_res = tokio::task::spawn_blocking(move || -> io::Result<bool> {
            let cleanup_tmp = || {
                let _ = std::fs::remove_file(&tmp_commit);
            };
            if !inner.enabled.load(Ordering::SeqCst)
                || inner.clear_epoch.load(Ordering::SeqCst) != start_epoch
            {
                cleanup_tmp();
                return Ok(false);
            }
            let file_name = format!("{vid}.{ext}");
            let target_path = inner.cache_dir.join(&file_name);
            if let Err(err) = std::fs::rename(&tmp_commit, &target_path) {
                cleanup_tmp();
                return Err(err);
            }

            let (save_seq, persisted) = {
                let mut index = inner.index.lock();
                if !inner.enabled.load(Ordering::SeqCst)
                    || inner.clear_epoch.load(Ordering::SeqCst) != start_epoch
                {
                    let _ = std::fs::remove_file(&target_path);
                    return Ok(false);
                }
                if let Some(prev) = index.entries.get(&vid) {
                    if prev.file_name != file_name
                        && is_safe_cache_file_name(&prev.video_id, &prev.file_name)
                    {
                        let _ = std::fs::remove_file(inner.cache_dir.join(&prev.file_name));
                    }
                }
                let ts = index.next_timestamp();
                index.entries.insert(
                    vid.clone(),
                    CachedTrackMeta {
                        video_id: vid.clone(),
                        file_name,
                        mime_type: stream_cloned.mime_type,
                        info: stream_cloned.info,
                        duration_secs: stream_cloned.duration_secs,
                        size_bytes: total_bytes,
                        last_accessed_unix: ts,
                        preference: Some(preference),
                        codec_preference: Some(codec_preference),
                        loudness_db: stream_cloned.loudness_db,
                    },
                );
                evict_to_budget(&inner.cache_dir, &mut index, Some(&vid));
                let save_seq = inner.index_save_seq.fetch_add(1, Ordering::SeqCst) + 1;
                (
                    save_seq,
                    PersistedIndex {
                        entries: index.entries.clone(),
                    },
                )
            };
            let _io_guard = inner.index_io_lock.lock();
            if inner.index_save_seq.load(Ordering::SeqCst) == save_seq
                && write_persisted_index(&inner.cache_dir, &persisted)
                && inner.index_save_seq.load(Ordering::SeqCst) == save_seq
            {
                inner.index_dirty.store(false, Ordering::Release);
            }
            Ok(true)
        })
        .await;

        match commit_res {
            Ok(Ok(true)) => true,
            Ok(Ok(false)) => {
                tracing::debug!(
                    "Discarded in-flight audio cache download for {video_id}: cache was cleared or disabled"
                );
                false
            }
            Ok(Err(err)) => {
                let _ = std::fs::remove_file(&tmp_path);
                tracing::debug!("Failed to store cached audio for {video_id}: {err}");
                false
            }
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_path);
                tracing::debug!("Failed to join audio cache store task for {video_id}: {err}");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AudioCache, CacheLookup, validate_downloaded_payload};
    use crate::config::{CodecPreference, QualityChangerConfig, QualityPreference};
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
            loudness_db: None,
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

    #[test]
    fn validates_downloaded_audio_payload_headers_content_type_and_length() {
        let mut valid_webm = vec![0x1A, 0x45, 0xDF, 0xA3];
        valid_webm.extend_from_slice(&[0u8; 64]);
        assert!(
            validate_downloaded_payload(
                Some("audio/webm; codecs=\"opus\""),
                Some(valid_webm.len() as u64),
                &valid_webm,
                "webm",
            )
            .is_ok()
        );
        assert!(
            validate_downloaded_payload(
                Some("application/octet-stream"),
                None,
                &valid_webm,
                "webm"
            )
            .is_ok()
        );

        let mut valid_m4a = vec![0x00, 0x00, 0x00, 0x18];
        valid_m4a.extend_from_slice(b"ftypM4A \x00\x00\x00\x00");
        assert!(
            validate_downloaded_payload(
                Some("audio/mp4; codecs=\"mp4a.40.2\""),
                Some(valid_m4a.len() as u64),
                &valid_m4a,
                "m4a",
            )
            .is_ok()
        );

        // Reject empty payload
        assert!(validate_downloaded_payload(Some("audio/webm"), Some(0), &[], "webm").is_err());

        // Reject HTML / JSON / image Content-Type even with valid container bytes
        assert!(
            validate_downloaded_payload(
                Some("text/html; charset=utf-8"),
                Some(valid_webm.len() as u64),
                &valid_webm,
                "webm",
            )
            .is_err()
        );
        assert!(
            validate_downloaded_payload(
                Some("application/json"),
                Some(valid_m4a.len() as u64),
                &valid_m4a,
                "m4a",
            )
            .is_err()
        );
        assert!(
            validate_downloaded_payload(
                Some("image/jpeg"),
                Some(valid_webm.len() as u64),
                &valid_webm,
                "webm",
            )
            .is_err()
        );

        // Reject truncated transfer (length mismatch)
        assert!(
            validate_downloaded_payload(
                Some("audio/webm"),
                Some((valid_webm.len() + 128) as u64),
                &valid_webm,
                "webm",
            )
            .is_err()
        );

        // Reject invalid / garbage container headers
        let garbage = b"<html><body>403 Forbidden</body></html>";
        assert!(
            validate_downloaded_payload(
                Some("audio/webm"),
                Some(garbage.len() as u64),
                garbage,
                "webm",
            )
            .is_err()
        );
        assert!(
            validate_downloaded_payload(
                Some("audio/mp4"),
                Some(garbage.len() as u64),
                garbage,
                "m4a",
            )
            .is_err()
        );
    }

    #[test]
    fn clear_epoch_and_disable_block_stale_in_flight_writes() {
        let dir = make_temp_dir("clear-epoch");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        let payload = vec![0x1A, 0x45, 0xDF, 0xA3, 0x01, 0x02, 0x03, 0x04];

        // Capture epoch before a user-triggered clear
        let stale_epoch = cache.inner.clear_epoch.load(Ordering::SeqCst);
        cache.clear();

        // Stale in-flight write must be rejected without touching index or leaving a file on disk
        let stored_after_clear = cache
            .put_bytes_guarded(
                "dQw4w9WgXcQ",
                &stream,
                &payload,
                QualityPreference::Best,
                CodecPreference::Opus,
                Some(stale_epoch),
            )
            .expect("guarded put after clear should return Ok(false)");
        assert!(!stored_after_clear);
        assert_eq!(cache.stats().entry_count, 0);
        assert!(!dir.join("dQw4w9WgXcQ.webm").exists());

        // Current epoch succeeds while enabled
        let current_epoch = cache.inner.clear_epoch.load(Ordering::SeqCst);
        let stored_when_enabled = cache
            .put_bytes_guarded(
                "dQw4w9WgXcQ",
                &stream,
                &payload,
                QualityPreference::Best,
                CodecPreference::Opus,
                Some(current_epoch),
            )
            .expect("guarded put with current epoch should succeed");
        assert!(stored_when_enabled);
        assert_eq!(cache.stats().entry_count, 1);

        // Disabling cache blocks guarded writes and new download acquisitions
        cache.set_enabled(false);
        assert!(cache.try_begin_download("9bZkp7q19f0").is_none());
        let stored_when_disabled = cache
            .put_bytes_guarded(
                "9bZkp7q19f0",
                &stream,
                &payload,
                QualityPreference::Best,
                CodecPreference::Opus,
                Some(current_epoch),
            )
            .expect("guarded put while disabled should return Ok(false)");
        assert!(!stored_when_disabled);
        assert_eq!(cache.stats().entry_count, 1);
        assert!(!dir.join("9bZkp7q19f0.webm").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_for_quality_distinguishes_exact_hit_from_stale_quality_hit_and_remove_evicts() {
        let dir = make_temp_dir("quality-lookup");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let low_opus = sample_stream("audio/webm; codecs=\"opus\"", "Opus");

        cache
            .put_bytes_with_prefs(
                "dQw4w9WgXcQ",
                &low_opus,
                &[0x1A, 0x45, 0xDF, 0xA3, 9, 9, 9, 9],
                QualityPreference::Low,
                CodecPreference::Opus,
            )
            .expect("store low opus track");

        // Matching quality & codec => ExactHit
        let low_opus_cfg = QualityChangerConfig {
            preference: QualityPreference::Low,
            codec_preference: CodecPreference::Opus,
            ..Default::default()
        };
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &low_opus_cfg),
            CacheLookup::ExactHit(_, _)
        ));

        // Matching quality with Auto codec => ExactHit
        let low_auto_cfg = QualityChangerConfig {
            preference: QualityPreference::Low,
            codec_preference: CodecPreference::Auto,
            ..Default::default()
        };
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &low_auto_cfg),
            CacheLookup::ExactHit(_, _)
        ));

        // Higher quality preference => StaleQualityHit (allows live upgrade + offline fallback)
        let best_opus_cfg = QualityChangerConfig {
            preference: QualityPreference::Best,
            codec_preference: CodecPreference::Opus,
            ..Default::default()
        };
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &best_opus_cfg),
            CacheLookup::StaleQualityHit(_, _)
        ));

        // Different codec preference (AAC vs cached Opus) => StaleQualityHit
        let low_aac_cfg = QualityChangerConfig {
            preference: QualityPreference::Low,
            codec_preference: CodecPreference::Aac,
            ..Default::default()
        };
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &low_aac_cfg),
            CacheLookup::StaleQualityHit(_, _)
        ));

        // Missing track => Miss
        assert!(matches!(
            cache.get_for_quality("9bZkp7q19f0", &low_opus_cfg),
            CacheLookup::Miss
        ));

        // remove() evicts index entry and backing file
        assert!(cache.remove("dQw4w9WgXcQ"));
        assert!(!cache.remove("dQw4w9WgXcQ"));
        assert!(!cache.remove("../evil"));
        assert!(!dir.join("dQw4w9WgXcQ.webm").exists());
        assert_eq!(cache.stats().entry_count, 0);
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &low_opus_cfg),
            CacheLookup::Miss
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn download_and_store_rejects_non_https_and_loopback_stream_urls() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = make_temp_dir("reject-unsafe-urls");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);

        let hits = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback cache test listener");
        let port = listener.local_addr().expect("listener addr").port();

        let hits_srv = Arc::clone(&hits);
        let server = tokio::spawn(async move {
            let webm_body: [u8; 8] = [0x1A, 0x45, 0xDF, 0xA3, 0x01, 0x02, 0x03, 0x04];
            while let Ok((mut socket, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/webm\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    webm_body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&webm_body).await;
                let _ = socket.shutdown().await;
            }
        });

        let mut http_stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        http_stream.url = format!("http://127.0.0.1:{port}/audio.webm");
        http_stream.content_length = 8;
        cache
            .download_and_store(
                "dQw4w9WgXcQ".into(),
                http_stream,
                QualityPreference::Best,
                CodecPreference::Opus,
            )
            .await;

        let mut loopback_https_stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        loopback_https_stream.url = format!("https://127.0.0.1:{port}/audio.webm");
        loopback_https_stream.content_length = 8;
        cache
            .download_and_store(
                "9bZkp7q19f0".into(),
                loopback_https_stream,
                QualityPreference::Best,
                CodecPreference::Opus,
            )
            .await;

        assert_eq!(cache.stats().entry_count, 0);
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loudness_db_persists_across_cache_and_legacy_index_defaults_to_none() {
        let dir = make_temp_dir("loudness-db");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);

        let mut stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        stream.loudness_db = Some(-3.75);
        let payload = vec![0x42u8; 1024];
        cache
            .put_bytes("dQw4w9WgXcQ", &stream, &payload)
            .expect("store stream with loudness_db");

        let (_path, restored) = cache.get("dQw4w9WgXcQ").expect("cache hit");
        assert_eq!(restored.loudness_db, Some(-3.75));

        // Legacy index.json without `loudness_db` field deserializes cleanly as `None`.
        let legacy_json = r#"{
            "entries": {
                "9bZkp7q19f0": {
                    "video_id": "9bZkp7q19f0",
                    "file_name": "9bZkp7q19f0.webm",
                    "mime_type": "audio/webm",
                    "info": {
                        "itag": 251,
                        "codec": "OPUS",
                        "bitrate_kbps": 160,
                        "sample_rate": 48000,
                        "quality_label": "OPUS • 160 kbps",
                        "source": "innertube-visionos"
                    },
                    "duration_secs": 200.0,
                    "size_bytes": 512,
                    "last_accessed_unix": 1700000000
                }
            }
        }"#;
        std::fs::write(dir.join("9bZkp7q19f0.webm"), vec![0x11u8; 512])
            .expect("write legacy cached bytes");
        std::fs::write(dir.join("index.json"), legacy_json).expect("write legacy index.json");

        let reloaded = AudioCache::new(dir.clone(), 1024 * 1024);
        let (_legacy_path, legacy_stream) = reloaded
            .get("9bZkp7q19f0")
            .expect("legacy cache entry must still resolve");
        assert_eq!(legacy_stream.loudness_db, None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn has_exact_quality_checks_disk_without_mutating_lru_or_index_json() {
        let dir = make_temp_dir("has-exact-quality");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);

        let opus_stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        let payload = vec![0x42u8; 1024];
        cache
            .put_bytes_with_prefs(
                "dQw4w9WgXcQ",
                &opus_stream,
                &payload,
                QualityPreference::High,
                CodecPreference::Opus,
            )
            .expect("store opus high track");

        let index_before = std::fs::read(dir.join("index.json")).expect("read index.json before");
        let accessed_before = cache
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("entry present")
            .last_accessed_unix;

        let exact_q = QualityChangerConfig {
            preference: QualityPreference::High,
            codec_preference: CodecPreference::Opus,
            ..Default::default()
        };
        let stale_quality = QualityChangerConfig {
            preference: QualityPreference::Low,
            codec_preference: CodecPreference::Opus,
            ..Default::default()
        };
        let stale_codec = QualityChangerConfig {
            preference: QualityPreference::High,
            codec_preference: CodecPreference::Aac,
            ..Default::default()
        };

        assert!(!cache.has_exact_quality("../bad", &exact_q));
        assert!(!cache.has_exact_quality("9bZkp7q19f0", &exact_q));
        assert!(!cache.has_exact_quality("dQw4w9WgXcQ", &stale_quality));
        assert!(!cache.has_exact_quality("dQw4w9WgXcQ", &stale_codec));
        assert!(cache.has_exact_quality("dQw4w9WgXcQ", &exact_q));

        let index_after = std::fs::read(dir.join("index.json")).expect("read index.json after");
        let accessed_after = cache
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("entry still present")
            .last_accessed_unix;
        assert_eq!(index_before, index_after);
        assert_eq!(accessed_before, accessed_after);

        // Missing backing file returns false without triggering a self-heal index rewrite.
        std::fs::remove_file(dir.join("dQw4w9WgXcQ.webm")).expect("remove backing audio file");
        assert!(!cache.has_exact_quality("dQw4w9WgXcQ", &exact_q));
        let index_after_delete =
            std::fs::read(dir.join("index.json")).expect("read index.json after delete");
        assert_eq!(index_before, index_after_delete);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_sweeps_unindexed_orphan_audio_and_tmp_files_while_preserving_indexed() {
        let dir = make_temp_dir("orphan-sweep");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");
        let payload = vec![0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3, 4];

        cache
            .put_bytes("dQw4w9WgXcQ", &stream, &payload)
            .expect("store indexed track");
        drop(cache);

        // Place unindexed orphan files directly inside cache_dir alongside an unrelated file.
        std::fs::write(dir.join("orphan_vid1.webm"), b"stale-webm").expect("write orphan webm");
        std::fs::write(dir.join("orphan_vid2.m4a"), b"stale-m4a").expect("write orphan m4a");
        std::fs::write(dir.join("partial_write.tmp"), b"stale-tmp").expect("write orphan tmp");
        std::fs::write(dir.join("notes.txt"), b"keep-me").expect("write unrelated file");

        let reloaded = AudioCache::new(dir.clone(), 1024 * 1024);
        assert!(!dir.join("orphan_vid1.webm").exists());
        assert!(!dir.join("orphan_vid2.m4a").exists());
        assert!(!dir.join("partial_write.tmp").exists());
        assert!(dir.join("notes.txt").exists());
        assert!(dir.join("dQw4w9WgXcQ.webm").exists());
        assert_eq!(reloaded.stats().entry_count, 1);
        assert!(reloaded.get("dQw4w9WgXcQ").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn has_any_tmp_files(dir: &std::path::Path) -> bool {
        std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                e.path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
            })
    }

    #[tokio::test]
    async fn streaming_download_and_store_enforces_cap_incrementally_and_cleans_tmp_on_failure() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = make_temp_dir("streaming-cap");
        let cache = AudioCache::new(dir.clone(), 1024);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback streaming test server");
        let addr = listener.local_addr().expect("local addr");

        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 1024];
                    let n = socket.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");

                    if first_line.contains("/valid-chunked") {
                        let header = "HTTP/1.1 200 OK\r\nContent-Type: audio/webm\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(header.as_bytes()).await;
                        let mut c1 = vec![0x1A, 0x45, 0xDF, 0xA3];
                        c1.extend_from_slice(&[0x11u8; 252]);
                        let c2 = vec![0x22u8; 256];
                        for chunk in [c1, c2] {
                            let len_line = format!("{:x}\r\n", chunk.len());
                            let _ = socket.write_all(len_line.as_bytes()).await;
                            let _ = socket.write_all(&chunk).await;
                            let _ = socket.write_all(b"\r\n").await;
                        }
                        let _ = socket.write_all(b"0\r\n\r\n").await;
                    } else if first_line.contains("/oversized-chunked") {
                        // No Content-Length header: exceeds 1024-byte cap across 3 chunks
                        let header = "HTTP/1.1 200 OK\r\nContent-Type: audio/webm\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(header.as_bytes()).await;
                        let mut c1 = vec![0x1A, 0x45, 0xDF, 0xA3];
                        c1.extend_from_slice(&[0xAAu8; 508]);
                        let c2 = vec![0xBBu8; 512];
                        let c3 = vec![0xCCu8; 64]; // pushes total to 1088 > 1024
                        for chunk in [c1, c2, c3] {
                            let len_line = format!("{:x}\r\n", chunk.len());
                            let _ = socket.write_all(len_line.as_bytes()).await;
                            let _ = socket.write_all(&chunk).await;
                            let _ = socket.write_all(b"\r\n").await;
                        }
                        let _ = socket.write_all(b"0\r\n\r\n").await;
                    } else if first_line.contains("/bad-magic") {
                        let body = b"<html><body>Not WebM</body></html>";
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/webm\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(body).await;
                    } else if first_line.contains("/truncated") {
                        let mut body = vec![0x1A, 0x45, 0xDF, 0xA3];
                        body.extend_from_slice(&[0x33u8; 60]);
                        let header = "HTTP/1.1 200 OK\r\nContent-Type: audio/webm\r\nContent-Length: 512\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&body).await;
                    }
                    let _ = socket.shutdown().await;
                });
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build client");
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");

        // 1. Oversized chunked stream aborts incrementally and leaves zero .tmp files
        let resp_over = client
            .get(format!("http://{addr}/oversized-chunked"))
            .send()
            .await
            .expect("send oversized-chunked");
        assert!(
            !cache
                .download_and_store_from_response(
                    "dQw4w9WgXcQ",
                    &stream,
                    QualityPreference::Best,
                    CodecPreference::Opus,
                    0,
                    1024,
                    resp_over,
                )
                .await
        );
        assert_eq!(cache.stats().entry_count, 0);
        assert!(!dir.join("dQw4w9WgXcQ.webm").exists());
        assert!(!has_any_tmp_files(&dir));

        // 2. Invalid container magic bytes fail early and clean up .tmp
        let resp_bad = client
            .get(format!("http://{addr}/bad-magic"))
            .send()
            .await
            .expect("send bad-magic");
        assert!(
            !cache
                .download_and_store_from_response(
                    "dQw4w9WgXcQ",
                    &stream,
                    QualityPreference::Best,
                    CodecPreference::Opus,
                    0,
                    1024,
                    resp_bad,
                )
                .await
        );
        assert_eq!(cache.stats().entry_count, 0);
        assert!(!has_any_tmp_files(&dir));

        // 3. Truncated Content-Length stream fails and cleans up .tmp
        let resp_trunc = client
            .get(format!("http://{addr}/truncated"))
            .send()
            .await
            .expect("send truncated");
        assert!(
            !cache
                .download_and_store_from_response(
                    "dQw4w9WgXcQ",
                    &stream,
                    QualityPreference::Best,
                    CodecPreference::Opus,
                    0,
                    1024,
                    resp_trunc,
                )
                .await
        );
        assert_eq!(cache.stats().entry_count, 0);
        assert!(!has_any_tmp_files(&dir));

        // 4. Valid chunked stream writes directly to .tmp, renames atomically, updates index, and leaves no .tmp
        let resp_ok = client
            .get(format!("http://{addr}/valid-chunked"))
            .send()
            .await
            .expect("send valid-chunked");
        assert!(
            cache
                .download_and_store_from_response(
                    "dQw4w9WgXcQ",
                    &stream,
                    QualityPreference::Best,
                    CodecPreference::Opus,
                    0,
                    1024,
                    resp_ok,
                )
                .await
        );
        assert_eq!(cache.stats().entry_count, 1);
        assert_eq!(cache.stats().total_bytes, 512);
        assert!(dir.join("dQw4w9WgXcQ.webm").exists());
        assert!(!has_any_tmp_files(&dir));

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn get_for_quality_updates_lru_immediately_and_flushes_index_async() {
        let dir = make_temp_dir("async-index-flush");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");

        cache
            .put_bytes_with_prefs(
                "dQw4w9WgXcQ",
                &stream,
                &[0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3, 4],
                QualityPreference::Best,
                CodecPreference::Opus,
            )
            .expect("put track");

        let before_ts = cache
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("entry exists")
            .last_accessed_unix;

        let q = QualityChangerConfig {
            preference: QualityPreference::Best,
            codec_preference: CodecPreference::Opus,
            ..Default::default()
        };
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &q),
            CacheLookup::ExactHit(_, _)
        ));

        let mem_ts = cache
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("entry exists")
            .last_accessed_unix;
        assert!(mem_ts > before_ts);

        tokio::time::sleep(std::time::Duration::from_millis(650)).await;
        let reloaded = AudioCache::new(dir.clone(), 1024 * 1024);
        let disk_ts = reloaded
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("reloaded entry exists")
            .last_accessed_unix;
        assert_eq!(disk_ts, mem_ts);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn flush_index_if_dirty_persists_pending_debounced_lru_hit_before_timer_fires() {
        let dir = make_temp_dir("shutdown-dirty-flush");
        let cache = AudioCache::new(dir.clone(), 1024 * 1024);
        let stream = sample_stream("audio/webm; codecs=\"opus\"", "Opus");

        cache
            .put_bytes_with_prefs(
                "dQw4w9WgXcQ",
                &stream,
                &[0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3, 4],
                QualityPreference::Best,
                CodecPreference::Opus,
            )
            .expect("put track");

        let before_ts = cache
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("entry exists")
            .last_accessed_unix;

        let q = QualityChangerConfig {
            preference: QualityPreference::Best,
            codec_preference: CodecPreference::Opus,
            ..Default::default()
        };
        assert!(matches!(
            cache.get_for_quality("dQw4w9WgXcQ", &q),
            CacheLookup::ExactHit(_, _)
        ));
        assert!(
            cache.inner.index_dirty.load(Ordering::Acquire),
            "index_dirty must remain true until index.json is actually persisted on disk"
        );

        let mem_ts = cache
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("entry exists")
            .last_accessed_unix;
        assert!(mem_ts > before_ts);

        // Immediately flush synchronously (simulating shutdown before the 500ms debounce timer fires)
        cache.flush_index_if_dirty();
        assert!(!cache.inner.index_dirty.load(Ordering::Acquire));

        let reloaded = AudioCache::new(dir.clone(), 1024 * 1024);
        let disk_ts = reloaded
            .inner
            .index
            .lock()
            .entries
            .get("dQw4w9WgXcQ")
            .expect("reloaded entry exists")
            .last_accessed_unix;
        assert_eq!(disk_ts, mem_ts);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
