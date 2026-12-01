use keyring::Entry;
use rustypipe::cache::CacheStorage;
use serde_json::Value;
use std::path::PathBuf;

const KEYRING_SERVICE: &str = "bragi-desktop";
const KEYRING_CACHE_USER: &str = "rustypipe-oauth-cache";
const KEYRING_YTM_COOKIE_USER: &str = "ytm-web-cookie";
const SENSITIVE_CACHE_KEYS: [&str; 2] = ["oauth_token", "auth_cookie"];
const CHUNK_MANIFEST_PREFIX: &str = "__BRAGI_CHUNKS__:";
/// Safely under Windows Credential Manager's 2560-byte UTF-16 credential blob limit (900 UTF-16 units = 1800 bytes).
const MAX_CHUNK_UTF16_UNITS: usize = 900;
const MAX_KEYRING_CHUNKS: usize = 32;

pub(super) trait SecretStore: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, value: &str) -> Result<(), String>;
    fn delete(&self);
}

trait KeyedSecretBackend: Send + Sync {
    fn get_key(&self, key: &str) -> Option<String>;
    fn set_key(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete_key(&self, key: &str);
}

struct OsKeyringBackend;

impl KeyedSecretBackend for OsKeyringBackend {
    fn get_key(&self, key: &str) -> Option<String> {
        Entry::new(KEYRING_SERVICE, key)
            .ok()
            .and_then(|entry| entry.get_password().ok())
            .filter(|secret| !secret.is_empty())
    }

    fn set_key(&self, key: &str, value: &str) -> Result<(), String> {
        let entry = Entry::new(KEYRING_SERVICE, key).map_err(|e| e.to_string())?;
        entry.set_password(value).map_err(|e| e.to_string())
    }

    fn delete_key(&self, key: &str) {
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, key) {
            let _ = entry.delete_credential();
        }
    }
}

/// Transparently chunks large secrets (>900 UTF-16 code units) across numbered OS keyring entries
/// so cookies and OAuth blobs never exceed Windows Credential Manager's 2560-byte limit.
struct ChunkedSecretStore<B: KeyedSecretBackend> {
    base_key: &'static str,
    backend: B,
}

impl ChunkedSecretStore<OsKeyringBackend> {
    const fn os(base_key: &'static str) -> Self {
        Self {
            base_key,
            backend: OsKeyringBackend,
        }
    }
}

impl<B: KeyedSecretBackend> ChunkedSecretStore<B> {
    fn chunk_key(&self, idx: usize) -> String {
        format!("{}#{idx}", self.base_key)
    }

    fn parse_chunk_count(raw: &str) -> Option<usize> {
        let count_str = raw.strip_prefix(CHUNK_MANIFEST_PREFIX)?;
        let count = count_str.trim().parse::<usize>().ok()?;
        (1..=MAX_KEYRING_CHUNKS).contains(&count).then_some(count)
    }

    fn split_by_utf16_limit(value: &str, max_utf16: usize) -> Vec<&str> {
        let mut chunks = Vec::new();
        let mut start = 0usize;
        let mut utf16_len = 0usize;
        for (byte_idx, ch) in value.char_indices() {
            let ch_units = ch.len_utf16();
            if utf16_len + ch_units > max_utf16 && byte_idx > start {
                chunks.push(&value[start..byte_idx]);
                start = byte_idx;
                utf16_len = 0;
            }
            utf16_len += ch_units;
        }
        if start < value.len() {
            chunks.push(&value[start..]);
        }
        chunks
    }

    fn clear_chunks_from(&self, start_idx: usize, end_exclusive: usize) {
        for idx in start_idx..end_exclusive {
            self.backend.delete_key(&self.chunk_key(idx));
        }
    }

    fn rollback_chunk_write(&self, previous_chunks: &[Option<String>], written_count: usize) {
        let prev_count = previous_chunks.len();
        for (idx, prev_val) in previous_chunks.iter().enumerate().take(written_count) {
            if let Some(old_chunk) = prev_val {
                let _ = self.backend.set_key(&self.chunk_key(idx), old_chunk);
            } else {
                self.backend.delete_key(&self.chunk_key(idx));
            }
        }
        if written_count > prev_count {
            self.clear_chunks_from(prev_count, written_count);
        }
    }
}

impl<B: KeyedSecretBackend> SecretStore for ChunkedSecretStore<B> {
    fn get(&self) -> Option<String> {
        let raw = self.backend.get_key(self.base_key)?;
        if let Some(count) = Self::parse_chunk_count(&raw) {
            let mut assembled = String::new();
            for idx in 0..count {
                let part = self.backend.get_key(&self.chunk_key(idx))?;
                assembled.push_str(&part);
            }
            (!assembled.is_empty()).then_some(assembled)
        } else {
            Some(raw)
        }
    }

    fn set(&self, value: &str) -> Result<(), String> {
        let prev_count = self
            .backend
            .get_key(self.base_key)
            .and_then(|raw| Self::parse_chunk_count(&raw))
            .unwrap_or(0);

        let total_utf16: usize = value.encode_utf16().count();
        if total_utf16 <= MAX_CHUNK_UTF16_UNITS {
            self.backend.set_key(self.base_key, value)?;
            if prev_count > 0 {
                self.clear_chunks_from(0, prev_count);
            }
            return Ok(());
        }

        let chunks = Self::split_by_utf16_limit(value, MAX_CHUNK_UTF16_UNITS);
        if chunks.len() > MAX_KEYRING_CHUNKS {
            return Err("Session credential is too large to store safely in keyring".into());
        }

        let previous_chunks: Vec<Option<String>> = (0..prev_count)
            .map(|idx| self.backend.get_key(&self.chunk_key(idx)))
            .collect();

        let mut written_count = 0usize;
        for (idx, chunk) in chunks.iter().enumerate() {
            if let Err(err) = self.backend.set_key(&self.chunk_key(idx), chunk) {
                self.rollback_chunk_write(&previous_chunks, written_count);
                return Err(err);
            }
            written_count += 1;
        }
        let manifest = format!("{CHUNK_MANIFEST_PREFIX}{}", chunks.len());
        if let Err(err) = self.backend.set_key(self.base_key, &manifest) {
            self.rollback_chunk_write(&previous_chunks, written_count);
            return Err(err);
        }

        if prev_count > chunks.len() {
            self.clear_chunks_from(chunks.len(), prev_count);
        }
        Ok(())
    }

    fn delete(&self) {
        let prev_count = self
            .backend
            .get_key(self.base_key)
            .and_then(|raw| Self::parse_chunk_count(&raw))
            .unwrap_or(0);
        self.clear_chunks_from(0, prev_count.max(MAX_KEYRING_CHUNKS));
        self.backend.delete_key(self.base_key);
    }
}

pub(super) fn clear_os_cache_secrets() {
    ChunkedSecretStore::os(KEYRING_CACHE_USER).delete();
}

/// Secure Windows Credential Manager store for YouTube Music (`music.youtube.com`) web cookies.
pub(crate) struct YtmCookieStore {
    secrets: Box<dyn SecretStore>,
}

impl YtmCookieStore {
    pub(super) fn new() -> Self {
        Self {
            secrets: Box::new(ChunkedSecretStore::os(KEYRING_YTM_COOKIE_USER)),
        }
    }

    #[cfg(test)]
    fn with_secret_store(secrets: Box<dyn SecretStore>) -> Self {
        Self { secrets }
    }

    pub(super) fn load(&self) -> Option<String> {
        self.secrets.get()
    }

    pub(super) fn save(&self, cookie: &str) -> Result<(), String> {
        self.secrets.set(cookie)
    }

    pub(super) fn clear(&self) {
        self.secrets.delete();
    }
}

/// CacheStorage adapter storing sensitive RustyPipe OAuth credentials exclusively in
/// Windows Credential Manager and non-sensitive cache data in an app-data file.
pub struct SecureCacheStorage {
    fallback_file: PathBuf,
    secrets: Box<dyn SecretStore>,
}

impl SecureCacheStorage {
    pub fn new(fallback_file: PathBuf) -> Self {
        Self {
            fallback_file,
            secrets: Box::new(ChunkedSecretStore::os(KEYRING_CACHE_USER)),
        }
    }

    #[cfg(test)]
    pub(super) fn with_secret_store(fallback_file: PathBuf, secrets: Box<dyn SecretStore>) -> Self {
        Self {
            fallback_file,
            secrets,
        }
    }

    fn write_sanitized_file(&self, obj: &serde_json::Map<String, Value>) {
        match serde_json::to_string(&Value::Object(obj.clone())) {
            Ok(serialized) => {
                if let Err(e) =
                    crate::config::atomic_write_file(&self.fallback_file, serialized.as_bytes())
                {
                    tracing::warn!("Failed to write sanitized RustyPipe cache file: {e}");
                }
            }
            Err(e) => {
                tracing::warn!("Failed to serialize sanitized RustyPipe cache: {e}");
            }
        }
    }
}

impl CacheStorage for SecureCacheStorage {
    fn write(&self, data: &str) {
        let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(data) else {
            tracing::warn!("Unexpected non-object RustyPipe cache payload; skipping persistence");
            return;
        };

        let mut secret_map = serde_json::Map::new();
        for key in SENSITIVE_CACHE_KEYS {
            if let Some(val) = obj.remove(key) {
                if !val.is_null() {
                    secret_map.insert(key.to_string(), val);
                }
            }
        }

        if secret_map.is_empty() {
            self.secrets.delete();
        } else {
            match serde_json::to_string(&Value::Object(secret_map)) {
                Ok(secret_json) => {
                    if let Err(e) = self.secrets.set(&secret_json) {
                        tracing::warn!("Failed to persist OAuth credentials to OS keyring: {e}");
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to serialize OAuth credentials for OS keyring: {e}");
                }
            }
        }

        self.write_sanitized_file(&obj);
    }

    fn read(&self) -> Option<String> {
        let mut base_map = std::fs::read_to_string(&self.fallback_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|val| match val {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default();

        let mut disk_had_sensitive = false;
        let mut legacy_disk_secrets = serde_json::Map::new();
        for key in SENSITIVE_CACHE_KEYS {
            if let Some(val) = base_map.remove(key) {
                disk_had_sensitive = true;
                if !val.is_null() {
                    legacy_disk_secrets.insert(key.to_string(), val);
                }
            }
        }

        let secret_obj = self
            .secrets
            .get()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|val| match val {
                Value::Object(map) => Some(map),
                _ => None,
            });

        let mut merged_secrets = serde_json::Map::new();
        if let Some(secret_map) = secret_obj {
            let has_non_secret_keys = secret_map
                .keys()
                .any(|k| !SENSITIVE_CACHE_KEYS.contains(&k.as_str()));
            if base_map.is_empty() && has_non_secret_keys {
                for (k, v) in &secret_map {
                    if !SENSITIVE_CACHE_KEYS.contains(&k.as_str()) {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }

            for key in SENSITIVE_CACHE_KEYS {
                if let Some(val) = secret_map.get(key) {
                    if !val.is_null() {
                        merged_secrets.insert(key.to_string(), val.clone());
                    }
                }
            }
        }

        if disk_had_sensitive {
            let mut needs_secret_migration = false;
            for (k, v) in legacy_disk_secrets {
                if !merged_secrets.contains_key(&k) {
                    merged_secrets.insert(k, v);
                    needs_secret_migration = true;
                }
            }

            if needs_secret_migration {
                match serde_json::to_string(&Value::Object(merged_secrets.clone())) {
                    Ok(secret_json) => {
                        if let Err(e) = self.secrets.set(&secret_json) {
                            tracing::warn!(
                                "Failed to migrate legacy OAuth credentials to OS keyring: {e}"
                            );
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Failed to serialize migrated OAuth credentials for OS keyring: {e}"
                        );
                    }
                }
            }

            self.write_sanitized_file(&base_map);
        }

        for (k, v) in merged_secrets {
            base_map.insert(k, v);
        }

        if base_map.is_empty() {
            None
        } else {
            serde_json::to_string(&Value::Object(base_map)).ok()
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(in crate::auth) struct MockSecretStore {
        slot: Arc<std::sync::Mutex<Option<String>>>,
    }

    impl MockSecretStore {
        pub(in crate::auth) fn new() -> (Self, Arc<std::sync::Mutex<Option<String>>>) {
            let slot = Arc::new(std::sync::Mutex::new(None));
            (Self { slot: slot.clone() }, slot)
        }
    }

    impl SecretStore for MockSecretStore {
        fn get(&self) -> Option<String> {
            self.slot.lock().unwrap().clone()
        }

        fn set(&self, value: &str) -> Result<(), String> {
            *self.slot.lock().unwrap() = Some(value.to_string());
            Ok(())
        }

        fn delete(&self) {
            *self.slot.lock().unwrap() = None;
        }
    }

    pub(in crate::auth) struct TempCacheFile(PathBuf);

    impl TempCacheFile {
        pub(in crate::auth) fn unique(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "bragi-test-{label}-{}-{id}.json",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            Self(path)
        }

        pub(in crate::auth) fn path(&self) -> PathBuf {
            self.0.clone()
        }
    }

    impl Drop for TempCacheFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn cache_storage_keeps_oauth_token_out_of_disk_file() {
        let temp = TempCacheFile::unique("isolate");
        let (store, slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let payload = json!({
            "oauth_token": {
                "token": "ya29.super-secret-access-token",
                "refresh_token": "1//super-secret-refresh-token"
            },
            "auth_cookie": "SAPISID=secret-cookie-value",
            "client_version": "2.20250401.01.00"
        });
        storage.write(&payload.to_string());

        let disk_contents =
            std::fs::read_to_string(temp.path()).expect("sanitized cache file should exist");
        assert!(!disk_contents.contains("oauth_token"));
        assert!(!disk_contents.contains("auth_cookie"));
        assert!(!disk_contents.contains("ya29.super-secret-access-token"));
        assert!(!disk_contents.contains("1//super-secret-refresh-token"));
        assert!(!disk_contents.contains("SAPISID=secret-cookie-value"));
        assert!(disk_contents.contains("2.20250401.01.00"));

        let stored_secret = slot
            .lock()
            .unwrap()
            .clone()
            .expect("secret should be persisted in mock store");
        assert!(stored_secret.contains("ya29.super-secret-access-token"));
        assert!(stored_secret.contains("SAPISID=secret-cookie-value"));

        let merged_raw = storage.read().expect("merged cache should be readable");
        let merged: Value = serde_json::from_str(&merged_raw).expect("valid merged JSON");
        assert_eq!(
            merged.pointer("/oauth_token/token").and_then(Value::as_str),
            Some("ya29.super-secret-access-token")
        );
        assert_eq!(
            merged.get("auth_cookie").and_then(Value::as_str),
            Some("SAPISID=secret-cookie-value")
        );
        assert_eq!(
            merged.get("client_version").and_then(Value::as_str),
            Some("2.20250401.01.00")
        );
    }

    #[test]
    fn cache_storage_handles_payload_over_2kb_without_stale_token() {
        let temp = TempCacheFile::unique("over2kb");
        let (store, _slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let initial = json!({
            "oauth_token": { "token": "tok_v1" },
            "client_version": "1.0"
        });
        storage.write(&initial.to_string());

        let large_js = "function decipher(a){return a.split('').reverse().join('');}//".repeat(80);
        assert!(large_js.len() > 4096);
        let refreshed = json!({
            "oauth_token": { "token": "tok_v2" },
            "client_version": "2.0",
            "deobfuscator": large_js
        });
        let refreshed_str = refreshed.to_string();
        assert!(refreshed_str.len() > 4096);
        storage.write(&refreshed_str);

        let disk_contents =
            std::fs::read_to_string(temp.path()).expect("sanitized cache file should exist");
        assert!(!disk_contents.contains("tok_v1"));
        assert!(!disk_contents.contains("tok_v2"));
        assert!(!disk_contents.contains("oauth_token"));

        let merged_raw = storage.read().expect("merged cache should be readable");
        let merged: Value = serde_json::from_str(&merged_raw).expect("valid merged JSON");
        assert_eq!(
            merged.pointer("/oauth_token/token").and_then(Value::as_str),
            Some("tok_v2")
        );
        assert_eq!(
            merged.get("deobfuscator").and_then(Value::as_str),
            Some(large_js.as_str())
        );
    }

    #[test]
    fn cache_storage_deletes_secret_when_oauth_token_cleared() {
        let temp = TempCacheFile::unique("clear");
        let (store, slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let with_token = json!({
            "oauth_token": { "token": "tok_active" },
            "client_version": "1.0"
        });
        storage.write(&with_token.to_string());
        assert!(slot.lock().unwrap().is_some());

        let cleared = json!({
            "oauth_token": null,
            "client_version": "1.0"
        });
        storage.write(&cleared.to_string());

        assert!(slot.lock().unwrap().is_none());

        let read_raw = storage.read().expect("non-secret cache should still exist");
        let read_val: Value = serde_json::from_str(&read_raw).expect("valid JSON");
        assert!(read_val.get("oauth_token").is_none());
        assert_eq!(
            read_val.get("client_version").and_then(Value::as_str),
            Some("1.0")
        );
    }

    #[test]
    fn cache_storage_migrates_legacy_plaintext_disk_file() {
        let temp = TempCacheFile::unique("legacy");
        let (store, slot) = MockSecretStore::new();
        let storage = SecureCacheStorage::with_secret_store(temp.path(), Box::new(store));

        let legacy_disk = json!({
            "oauth_token": { "token": "legacy_plaintext_tok" },
            "client_version": "legacy_1.0"
        });
        std::fs::write(temp.path(), legacy_disk.to_string()).expect("seed legacy disk file");

        let read_raw = storage.read().expect("legacy cache should be readable");
        let read_val: Value = serde_json::from_str(&read_raw).expect("valid JSON");
        assert_eq!(
            read_val
                .pointer("/oauth_token/token")
                .and_then(Value::as_str),
            Some("legacy_plaintext_tok")
        );
        assert_eq!(
            read_val.get("client_version").and_then(Value::as_str),
            Some("legacy_1.0")
        );

        let migrated_secret = slot
            .lock()
            .unwrap()
            .clone()
            .expect("legacy token should be migrated into mock keyring");
        assert!(migrated_secret.contains("legacy_plaintext_tok"));

        let rewritten_disk =
            std::fs::read_to_string(temp.path()).expect("sanitized disk file should remain");
        assert!(!rewritten_disk.contains("oauth_token"));
        assert!(!rewritten_disk.contains("legacy_plaintext_tok"));
        assert!(rewritten_disk.contains("legacy_1.0"));
    }

    #[test]
    fn ytm_cookie_store_uses_secret_store_only() {
        let (mock, slot) = MockSecretStore::new();
        let store = YtmCookieStore::with_secret_store(Box::new(mock));
        assert!(store.load().is_none());

        store
            .save("SAPISID=mock_secret; SID=mock_sid")
            .expect("save cookie");
        assert_eq!(
            store.load().as_deref(),
            Some("SAPISID=mock_secret; SID=mock_sid")
        );
        assert_eq!(
            slot.lock().unwrap().as_deref(),
            Some("SAPISID=mock_secret; SID=mock_sid")
        );

        store.clear();
        assert!(store.load().is_none());
        assert!(slot.lock().unwrap().is_none());
    }

    struct MockKeyedStore {
        map: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
    }

    impl MockKeyedStore {
        fn new() -> (
            Self,
            Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
        ) {
            let map = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
            (Self { map: map.clone() }, map)
        }
    }

    impl KeyedSecretBackend for MockKeyedStore {
        fn get_key(&self, key: &str) -> Option<String> {
            self.map.lock().unwrap().get(key).cloned()
        }

        fn set_key(&self, key: &str, value: &str) -> Result<(), String> {
            // Enforce Windows Credential Manager's 2560-byte UTF-16 ceiling inside the test!
            let utf16_bytes = value.encode_utf16().count() * 2;
            if utf16_bytes > 2560 {
                return Err(format!(
                    "Attribute 'password encoded as UTF-16' is longer than platform limit of 2560 bytes ({utf16_bytes})"
                ));
            }
            self.map
                .lock()
                .unwrap()
                .insert(key.to_string(), value.to_string());
            Ok(())
        }

        fn delete_key(&self, key: &str) {
            self.map.lock().unwrap().remove(key);
        }
    }

    #[test]
    fn chunked_secret_store_handles_6kb_cookie_within_windows_limit() {
        let (backend, map) = MockKeyedStore::new();
        let store = ChunkedSecretStore {
            base_key: "ytm-web-cookie",
            backend,
        };

        let large_cookie = format!("SAPISID=abc/123; SID={}", "X".repeat(6000));
        assert!(large_cookie.len() > 6000);

        store
            .set(&large_cookie)
            .expect("6KB secret should store cleanly across chunks");

        {
            let entries = map.lock().unwrap();
            assert!(entries.len() >= 7);
            for (k, v) in entries.iter() {
                assert!(
                    v.encode_utf16().count() <= MAX_CHUNK_UTF16_UNITS,
                    "entry {k} exceeded max chunk size"
                );
            }
        }

        assert_eq!(store.get().as_deref(), Some(large_cookie.as_str()));

        // Overwrite with small secret -> cleans up old chunk entries
        store.set("SAPISID=small; SID=1").expect("shrink overwrite");
        assert_eq!(store.get().as_deref(), Some("SAPISID=small; SID=1"));
        assert_eq!(map.lock().unwrap().len(), 1);

        // Delete removes everything
        store.set(&large_cookie).expect("re-store large");
        store.delete();
        assert!(store.get().is_none());
        assert!(map.lock().unwrap().is_empty());
    }

    type KeyedMap = Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>;

    struct FaultyKeyedStore {
        map: KeyedMap,
        fail_on_key: Arc<std::sync::Mutex<Option<String>>>,
    }

    impl FaultyKeyedStore {
        fn new() -> (Self, KeyedMap, Arc<std::sync::Mutex<Option<String>>>) {
            let map = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
            let fail_on_key = Arc::new(std::sync::Mutex::new(None));
            (
                Self {
                    map: map.clone(),
                    fail_on_key: fail_on_key.clone(),
                },
                map,
                fail_on_key,
            )
        }
    }

    impl KeyedSecretBackend for FaultyKeyedStore {
        fn get_key(&self, key: &str) -> Option<String> {
            self.map.lock().unwrap().get(key).cloned()
        }

        fn set_key(&self, key: &str, value: &str) -> Result<(), String> {
            if self.fail_on_key.lock().unwrap().as_deref() == Some(key) {
                return Err("simulated keyring failure".into());
            }
            let utf16_bytes = value.encode_utf16().count() * 2;
            if utf16_bytes > 2560 {
                return Err(format!(
                    "Attribute 'password encoded as UTF-16' is longer than platform limit of 2560 bytes ({utf16_bytes})"
                ));
            }
            self.map
                .lock()
                .unwrap()
                .insert(key.to_string(), value.to_string());
            Ok(())
        }

        fn delete_key(&self, key: &str) {
            self.map.lock().unwrap().remove(key);
        }
    }

    #[test]
    fn chunked_secret_store_delete_cleans_orphaned_chunks_above_8_without_manifest() {
        let (backend, map, _fail_on_key) = FaultyKeyedStore::new();
        let store = ChunkedSecretStore {
            base_key: "ytm-web-cookie",
            backend,
        };

        {
            let mut entries = map.lock().unwrap();
            entries.insert("ytm-web-cookie#0".to_string(), "chunk0".to_string());
            entries.insert("ytm-web-cookie#8".to_string(), "chunk8".to_string());
            entries.insert("ytm-web-cookie#15".to_string(), "chunk15".to_string());
            entries.insert("ytm-web-cookie#31".to_string(), "chunk31".to_string());
        }
        store.delete();
        assert!(map.lock().unwrap().is_empty());
        assert!(store.get().is_none());

        {
            let mut entries = map.lock().unwrap();
            entries.insert(
                "ytm-web-cookie".to_string(),
                "corrupted-non-manifest-value".to_string(),
            );
            entries.insert("ytm-web-cookie#0".to_string(), "chunk0".to_string());
            entries.insert("ytm-web-cookie#8".to_string(), "chunk8".to_string());
            entries.insert("ytm-web-cookie#15".to_string(), "chunk15".to_string());
            entries.insert("ytm-web-cookie#31".to_string(), "chunk31".to_string());
        }
        store.delete();
        assert!(map.lock().unwrap().is_empty());
        assert!(store.get().is_none());
    }

    #[test]
    fn chunked_secret_store_set_rolls_back_fresh_write_on_mid_chunk_or_manifest_failure() {
        let (backend, map, fail_on_key) = FaultyKeyedStore::new();
        let store = ChunkedSecretStore {
            base_key: "ytm-web-cookie",
            backend,
        };

        let large_cookie_10_chunks = "A".repeat(900 * 9 + 100);
        assert_eq!(
            ChunkedSecretStore::<FaultyKeyedStore>::split_by_utf16_limit(
                &large_cookie_10_chunks,
                MAX_CHUNK_UTF16_UNITS
            )
            .len(),
            10
        );

        *fail_on_key.lock().unwrap() = Some("ytm-web-cookie#3".to_string());
        assert!(store.set(&large_cookie_10_chunks).is_err());
        assert!(map.lock().unwrap().is_empty());
        assert!(store.get().is_none());

        *fail_on_key.lock().unwrap() = Some("ytm-web-cookie".to_string());
        assert!(store.set(&large_cookie_10_chunks).is_err());
        assert!(map.lock().unwrap().is_empty());
        assert!(store.get().is_none());
    }

    #[test]
    fn chunked_secret_store_set_restores_previous_secret_on_overwrite_failure() {
        let (backend, map, fail_on_key) = FaultyKeyedStore::new();
        let store = ChunkedSecretStore {
            base_key: "ytm-web-cookie",
            backend,
        };

        let secret_v1 = format!("v1-{}", "1".repeat(900 * 9 + 100));
        let secret_v2 = format!("v2-{}", "2".repeat(900 * 13 + 100));
        let secret_v3 = format!("v3-{}", "3".repeat(900 * 3 + 100));
        assert_eq!(
            ChunkedSecretStore::<FaultyKeyedStore>::split_by_utf16_limit(
                &secret_v1,
                MAX_CHUNK_UTF16_UNITS
            )
            .len(),
            10
        );
        assert_eq!(
            ChunkedSecretStore::<FaultyKeyedStore>::split_by_utf16_limit(
                &secret_v2,
                MAX_CHUNK_UTF16_UNITS
            )
            .len(),
            14
        );
        assert_eq!(
            ChunkedSecretStore::<FaultyKeyedStore>::split_by_utf16_limit(
                &secret_v3,
                MAX_CHUNK_UTF16_UNITS
            )
            .len(),
            4
        );

        store
            .set(&secret_v1)
            .expect("initial 10-chunk secret should save");
        assert_eq!(store.get().as_deref(), Some(secret_v1.as_str()));

        *fail_on_key.lock().unwrap() = Some("ytm-web-cookie#11".to_string());
        assert!(store.set(&secret_v2).is_err());
        assert_eq!(store.get().as_deref(), Some(secret_v1.as_str()));
        {
            let entries = map.lock().unwrap();
            assert_eq!(entries.len(), 11);
            for idx in 10..14 {
                assert!(!entries.contains_key(&format!("ytm-web-cookie#{idx}")));
            }
        }

        *fail_on_key.lock().unwrap() = Some("ytm-web-cookie".to_string());
        assert!(store.set(&secret_v3).is_err());
        assert_eq!(store.get().as_deref(), Some(secret_v1.as_str()));
        assert_eq!(map.lock().unwrap().len(), 11);
    }
}
