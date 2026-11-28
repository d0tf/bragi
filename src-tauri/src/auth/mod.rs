use crate::models::{AuthState, DeviceLoginPrompt};
use keyring::Entry;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, COOKIE, ORIGIN, REFERER, USER_AGENT};
use reqwest::Client;
use rustypipe::cache::CacheStorage;
use rustypipe::client::{OauthDeviceCode, RustyPipe};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const KEYRING_SERVICE: &str = "bragi-desktop";
const KEYRING_CACHE_USER: &str = "rustypipe-oauth-cache";
const KEYRING_YTM_COOKIE_USER: &str = "ytm-web-cookie";
const SENSITIVE_CACHE_KEYS: [&str; 2] = ["oauth_token", "auth_cookie"];
const CHUNK_MANIFEST_PREFIX: &str = "__BRAGI_CHUNKS__:";
/// Safely under Windows Credential Manager's 2560-byte UTF-16 credential blob limit (900 UTF-16 units = 1800 bytes).
const MAX_CHUNK_UTF16_UNITS: usize = 900;
const MAX_KEYRING_CHUNKS: usize = 32;
const ESSENTIAL_YTM_COOKIES: [&str; 16] = [
    "SAPISID",
    "APISID",
    "SID",
    "HSID",
    "SSID",
    "LOGIN_INFO",
    "SIDCC",
    "SOCS",
    "__Secure-1PSID",
    "__Secure-3PSID",
    "__Secure-1PAPISID",
    "__Secure-3PAPISID",
    "__Secure-1PSIDTS",
    "__Secure-3PSIDTS",
    "__Secure-1PSIDCC",
    "__Secure-3PSIDCC",
];
const MIN_DEVICE_POLL_INTERVAL_SECS: u64 = 5;
const MAX_DEVICE_POLL_INTERVAL_SECS: u64 = 30;
const SLOW_DOWN_BACKOFF_STEP_SECS: u64 = 5;
pub const YTM_WEB_ORIGIN: &str = "https://music.youtube.com";
pub const YTM_WEB_CLIENT_VERSION: &str = "1.20250401.01.00";
const YTM_WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36";

trait SecretStore: Send + Sync {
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

        for (idx, chunk) in chunks.iter().enumerate() {
            self.backend.set_key(&self.chunk_key(idx), chunk)?;
        }
        let manifest = format!("{CHUNK_MANIFEST_PREFIX}{}", chunks.len());
        self.backend.set_key(self.base_key, &manifest)?;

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
        self.clear_chunks_from(0, prev_count.max(8));
        self.backend.delete_key(self.base_key);
    }
}

/// Secure Windows Credential Manager store for YouTube Music (`music.youtube.com`) web cookies.
struct YtmCookieStore {
    secrets: Box<dyn SecretStore>,
}

impl YtmCookieStore {
    fn new() -> Self {
        Self {
            secrets: Box::new(ChunkedSecretStore::os(KEYRING_YTM_COOKIE_USER)),
        }
    }

    #[cfg(test)]
    fn with_secret_store(secrets: Box<dyn SecretStore>) -> Self {
        Self { secrets }
    }

    fn load(&self) -> Option<String> {
        self.secrets.get()
    }

    fn save(&self, cookie: &str) -> Result<(), String> {
        self.secrets.set(cookie)
    }

    fn clear(&self) {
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
    fn with_secret_store(fallback_file: PathBuf, secrets: Box<dyn SecretStore>) -> Self {
        Self {
            fallback_file,
            secrets,
        }
    }

    fn write_sanitized_file(&self, obj: &serde_json::Map<String, Value>) {
        match serde_json::to_string(&Value::Object(obj.clone())) {
            Ok(serialized) => {
                if let Some(parent) = self.fallback_file.parent() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        tracing::warn!("Failed to create RustyPipe cache directory: {e}");
                        return;
                    }
                }
                if let Err(e) = std::fs::write(&self.fallback_file, serialized) {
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

struct PendingDeviceLogin {
    code: OauthDeviceCode,
    poll_interval_secs: u64,
    next_poll_at: Instant,
}

fn is_oauth_slow_down_error(err_msg: &str) -> bool {
    err_msg.to_ascii_lowercase().contains("slow_down")
}

fn compute_next_poll_interval_secs(current_secs: u64, slowed_down: bool) -> u64 {
    let base = current_secs.max(MIN_DEVICE_POLL_INTERVAL_SECS);
    if slowed_down {
        base.saturating_add(SLOW_DOWN_BACKOFF_STEP_SECS)
            .min(MAX_DEVICE_POLL_INTERVAL_SECS)
    } else {
        base.min(MAX_DEVICE_POLL_INTERVAL_SECS)
    }
}

pub fn extract_sapisid(cookie: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    for part in cookie.split(';') {
        let trimmed = part.trim();
        if let Some((name, value)) = trimmed.split_once('=') {
            let n = name.trim();
            let v = value.trim();
            if v.is_empty() {
                continue;
            }
            if n == "SAPISID" {
                return Some(v.to_string());
            }
            if n == "__Secure-3PAPISID" || n == "__Secure-1PAPISID" {
                fallback = Some(v.to_string());
            }
        }
    }
    fallback
}

pub fn build_sapisidhash_header(cookie: &str, origin: &str, unix_secs: i64) -> Option<String> {
    let sapisid = extract_sapisid(cookie)?;
    let mut hasher = Sha1::new();
    hasher.update(format!("{unix_secs} {sapisid} {origin}").as_bytes());
    let digest = hex::encode(hasher.finalize());
    Some(format!("SAPISIDHASH {unix_secs}_{digest}"))
}

pub fn build_web_remix_auth_headers(cookie: &str) -> Result<HeaderMap, String> {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let auth_val = build_sapisidhash_header(cookie, YTM_WEB_ORIGIN, now_secs)
        .ok_or_else(|| "YouTube Music cookie is missing SAPISID / __Secure-3PAPISID".to_string())?;

    let mut headers = HeaderMap::new();
    headers.insert(
        COOKIE,
        HeaderValue::from_str(cookie).map_err(|_| "Cookie contains invalid header characters")?,
    );
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&auth_val).map_err(|_| "Failed to format SAPISIDHASH header")?,
    );
    headers.insert(ORIGIN, HeaderValue::from_static(YTM_WEB_ORIGIN));
    headers.insert(REFERER, HeaderValue::from_static("https://music.youtube.com/"));
    headers.insert("X-Origin", HeaderValue::from_static(YTM_WEB_ORIGIN));
    headers.insert("X-Goog-AuthUser", HeaderValue::from_static("0"));
    headers.insert("X-YouTube-Client-Name", HeaderValue::from_static("67"));
    headers.insert(
        "X-YouTube-Client-Version",
        HeaderValue::from_static(YTM_WEB_CLIENT_VERSION),
    );
    headers.insert(USER_AGENT, HeaderValue::from_static(YTM_WEB_UA));
    Ok(headers)
}

/// Normalize user-pasted cookie input from:
/// 1. Copy as cURL (cmd on Windows with `^"` escaping) & Copy as cURL (bash)
/// 2. Copy as PowerShell (`System.Net.Cookie("NAME", "VALUE")`)
/// 3. Copy as fetch (`"cookie": "..."`)
/// 4. Netscape `cookies.txt` export (`.youtube.com` / `music.youtube.com` rows)
/// 5. Raw `Cookie:` header (`SAPISID=...; SID=...`)
pub fn parse_cookie_input(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Please paste a YouTube Music cookie, cURL command, or import a cookies.txt file.".into());
    }

    // 1. Copy as PowerShell (`New-Object System.Net.Cookie("NAME", "VALUE", ...)`)
    if trimmed.contains("System.Net.Cookie") {
        if let Some(cookie) = extract_powershell_cookies(trimmed) {
            return validate_normalized_cookie(&cookie);
        }
    }

    // 2. Copy as cURL (Windows cmd `^"` or bash `'...'` / `"..."`)
    let lower_raw = trimmed.to_ascii_lowercase();
    if lower_raw.starts_with("curl ")
        || lower_raw.contains(" -h ")
        || lower_raw.contains(" -b ")
        || lower_raw.contains("--cookie")
    {
        if let Some(cookie) = extract_curl_cookie(trimmed, &lower_raw) {
            return validate_normalized_cookie(&cookie);
        }
    }

    // 3. Copy as fetch (`"cookie": "..."`)
    if trimmed.contains("fetch(") || lower_raw.contains("\"cookie\"") {
        if let Some(cookie) = extract_fetch_cookie(trimmed, &lower_raw) {
            return validate_normalized_cookie(&cookie);
        }
    }

    // 4. Netscape cookies.txt format (tab-separated 7-column rows)
    let mut netscape_pairs: Vec<String> = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() >= 7 {
            let domain = cols[0].trim().to_ascii_lowercase();
            if domain.ends_with("youtube.com") || domain == ".youtube.com" {
                let name = cols[5].trim();
                let value = cols[6].trim();
                if !name.is_empty() {
                    netscape_pairs.push(format!("{name}={value}"));
                }
            }
        }
    }
    if !netscape_pairs.is_empty() {
        return validate_normalized_cookie(&netscape_pairs.join("; "));
    }

    // 5. Raw Cookie header (optionally prefixed with "Cookie:" or "cookie:")
    let stripped = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed)
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .replace(['\r', '\n'], "");

    validate_normalized_cookie(&stripped)
}

fn unescape_windows_cmd_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '^' {
            if let Some(&next) = chars.peek() {
                if next == '\r' || next == '\n' {
                    chars.next();
                    if next == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    continue;
                }
                out.push(chars.next().unwrap());
                continue;
            }
        }
        if c != '\r' && c != '\n' {
            out.push(c);
        }
    }
    out
}

fn extract_curl_cookie(raw: &str, lower: &str) -> Option<String> {
    // First check Windows Chrome/Edge "Copy as cURL (cmd)" which wraps flags with `^"...^"`
    for needle in ["-h ^\"cookie:", "-b ^\"", "--cookie ^\""] {
        if let Some(pos) = lower.find(needle) {
            let start = pos + needle.len();
            if let Some(end_rel) = raw[start..].find("^\"") {
                let value = unescape_windows_cmd_value(raw[start..start + end_rel].trim());
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }

    // Standard bash / zsh / POSIX cURL flags
    for (needle, quote) in [
        ("-h 'cookie:", '\''),
        ("-h \"cookie:", '"'),
        ("-b '", '\''),
        ("-b \"", '"'),
        ("--cookie '", '\''),
        ("--cookie \"", '"'),
    ] {
        if let Some(pos) = lower.find(needle) {
            let start = pos + needle.len();
            if let Some(end_rel) = raw[start..].find(quote) {
                let value = raw[start..start + end_rel]
                    .trim()
                    .replace(['\r', '\n'], "");
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn extract_powershell_cookies(raw: &str) -> Option<String> {
    let mut pairs = Vec::new();
    let mut cursor = 0;
    let marker = "System.Net.Cookie(";
    while let Some(rel) = raw[cursor..].find(marker) {
        let args_start = cursor + rel + marker.len();
        let Some(args_end_rel) = raw[args_start..].find(')') else {
            break;
        };
        let args = &raw[args_start..args_start + args_end_rel];
        let quoted: Vec<String> = parse_quoted_tokens(args);
        if quoted.len() >= 2 && !quoted[0].is_empty() {
            pairs.push(format!("{}={}", quoted[0], quoted[1]));
        }
        cursor = args_start + args_end_rel + 1;
    }
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join("; "))
    }
}

fn parse_quoted_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' || c == '\'' {
            let quote = c;
            let mut val = String::new();
            while let Some(ch) = chars.next() {
                if ch == '`' || ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        val.push(escaped);
                        continue;
                    }
                }
                if ch == quote {
                    break;
                }
                val.push(ch);
            }
            tokens.push(val);
        }
    }
    tokens
}

fn extract_fetch_cookie(raw: &str, lower: &str) -> Option<String> {
    let pos = lower.find("\"cookie\"")?;
    let after_key = &raw[pos + "\"cookie\"".len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    let quote = after_colon.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &after_colon[1..];
    let mut val = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(esc) = chars.next() {
                val.push(esc);
                continue;
            }
        }
        if ch == quote {
            break;
        }
        val.push(ch);
    }
    let cleaned = val.trim().replace(['\r', '\n'], "");
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Deduplicate and keep only essential YouTube Music auth cookies, dropping bulky tracking/UI cookies.
pub fn compact_ytm_cookie(cookie: &str) -> String {
    let mut ordered: Vec<(String, String)> = Vec::new();
    for part in cookie.split(';') {
        let trimmed = part.trim();
        let Some((raw_name, raw_val)) = trimmed.split_once('=') else {
            continue;
        };
        let name = raw_name.trim();
        let val = raw_val.trim();
        if name.is_empty() || val.is_empty() {
            continue;
        }
        if !ESSENTIAL_YTM_COOKIES.contains(&name) {
            continue;
        }
        if let Some(existing) = ordered.iter_mut().find(|(k, _)| k == name) {
            existing.1 = val.to_string();
        } else {
            ordered.push((name.to_string(), val.to_string()));
        }
    }
    ordered
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

fn validate_normalized_cookie(cookie: &str) -> Result<String, String> {
    let cleaned = cookie.trim();
    if cleaned.chars().any(|c| c.is_control()) {
        return Err("Cookie contains invalid control characters.".into());
    }
    if extract_sapisid(cleaned).is_none() {
        return Err(
            "Missing SAPISID / __Secure-3PAPISID cookie. Make sure you are signed in to music.youtube.com before copying cookies."
                .into(),
        );
    }
    let compacted = compact_ytm_cookie(cleaned);
    if extract_sapisid(&compacted).is_none() {
        return Ok(cleaned.to_string());
    }
    Ok(compacted)
}

/// Allowlist for navigations inside the ephemeral YouTube Music sign-in WebView2 popup.
/// Permits `about:blank` and HTTPS navigations to Google / YouTube auth origins (including
/// subdomains needed for Google 2FA, passkey, and challenge frames) while rejecting insecure
/// schemes and unrelated third-party hosts.
pub fn is_allowed_login_navigation_url(url: &url::Url) -> bool {
    if url.as_str().eq_ignore_ascii_case("about:blank") {
        return true;
    }
    if url.scheme() != "https" {
        return false;
    }
    let Some(raw_host) = url.host_str() else {
        return false;
    };
    let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.starts_with('.') {
        return false;
    }
    matches!(
        host.as_str(),
        "accounts.google.com"
            | "music.youtube.com"
            | "www.youtube.com"
            | "youtube.com"
            | "myaccount.google.com"
            | "gds.google.com"
    ) || host.ends_with(".google.com")
        || host.ends_with(".youtube.com")
        || host.ends_with(".gstatic.com")
        || host.ends_with(".googleusercontent.com")
}

/// Remove an ephemeral WebView2 profile directory with bounded retries so child processes
/// (`msedgewebview2.exe`) have time to release SQLite file locks after window destruction.
pub async fn purge_dir_with_retry(path: &std::path::Path) {
    if !path.exists() {
        return;
    }
    const MAX_ATTEMPTS: usize = 8;
    let mut last_err = None;
    for attempt in 0..MAX_ATTEMPTS {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                last_err = Some(e);
                if attempt + 1 < MAX_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        }
    }
    if path.exists() {
        tracing::warn!(
            "Failed to purge ephemeral WebView profile directory {} after {MAX_ATTEMPTS} attempts: {:?}",
            path.display(),
            last_err
        );
    }
}

pub struct AuthManager {
    pending_code: Arc<Mutex<Option<PendingDeviceLogin>>>,
    state: Arc<Mutex<AuthState>>,
    ytm_cookie: Arc<Mutex<Option<String>>>,
    cookie_store: YtmCookieStore,
    fallback_file: PathBuf,
    webview_profile_dir: PathBuf,
    login_generation: Arc<AtomicU64>,
}

impl AuthManager {
    pub fn new(fallback_file: PathBuf, webview_profile_dir: PathBuf) -> Self {
        Self {
            pending_code: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(AuthState::default())),
            ytm_cookie: Arc::new(Mutex::new(None)),
            cookie_store: YtmCookieStore::new(),
            fallback_file,
            webview_profile_dir,
            login_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub async fn get_state(&self) -> AuthState {
        self.state.lock().await.clone()
    }

    pub async fn get_ytm_cookie(&self) -> Option<String> {
        self.ytm_cookie.lock().await.clone()
    }

    pub fn next_login_generation(&self) -> u64 {
        self.login_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn is_login_generation_current(&self, generation: u64) -> bool {
        self.login_generation.load(Ordering::SeqCst) == generation
    }

    pub async fn purge_webview_profile_dir(&self) {
        purge_dir_with_retry(&self.webview_profile_dir).await;
    }

    /// Check if an existing YouTube Music web session cookie (or legacy OAuth token) is valid on startup.
    pub async fn check_existing_session(&self, http: &Client, rp: &RustyPipe) -> AuthState {
        if self.webview_profile_dir.exists() {
            self.purge_webview_profile_dir().await;
        }

        if let Some(cookie) = self.cookie_store.load() {
            if let Some(profile) = fetch_web_remix_profile(http, &cookie).await {
                *self.ytm_cookie.lock().await = Some(cookie.clone());
                let _ = rp.user_auth_set_cookie(&cookie).await;
                *self.state.lock().await = profile.clone();
                return profile;
            }
            tracing::warn!("Cached YouTube Music web cookie expired or invalid; clearing");
            self.cookie_store.clear();
            let _ = rp.user_auth_remove_cookie().await;
        }

        // Legacy fallback: check existing RustyPipe OAuth token
        let logged_in = rp.user_auth_check_login().await.is_ok();
        let next = if logged_in {
            build_authenticated_state(http, rp).await
        } else {
            AuthState::default()
        };
        *self.state.lock().await = next.clone();
        next
    }

    /// Validate a YouTube Music session cookie live against `music.youtube.com/youtubei/v1/account/account_menu`,
    /// persist it exclusively in Windows Credential Manager, and update active auth state.
    pub async fn complete_cookie_login(
        &self,
        http: &Client,
        rp: &RustyPipe,
        raw_input: &str,
        expected_generation: Option<u64>,
    ) -> Result<AuthState, String> {
        let cookie = parse_cookie_input(raw_input)?;
        let profile = fetch_web_remix_profile(http, &cookie)
            .await
            .ok_or_else(|| {
                "Could not verify YouTube Music session. Make sure you are signed in on music.youtube.com and try again."
                    .to_string()
            })?;

        if let Some(generation) = expected_generation {
            if !self.is_login_generation_current(generation) {
                return Err("Sign-in was cancelled".into());
            }
        }

        self.cookie_store
            .save(&cookie)
            .map_err(|e| format!("Failed to store session securely in Windows Credential Manager: {e}"))?;

        // Best-effort sync to RustyPipe cookie store so music_* helpers also work when available
        if let Err(e) = rp.user_auth_set_cookie(&cookie).await {
            tracing::warn!("RustyPipe cookie sync skipped (direct WEB_REMIX remains active): {e}");
        }

        *self.ytm_cookie.lock().await = Some(cookie);
        *self.state.lock().await = profile.clone();
        Ok(profile)
    }

    /// Step 1: Request a Google OAuth Device Code and return the pre-filled URL
    /// (`https://www.google.com/device?user_code=...`) to open in the user's default browser.
    pub async fn begin_default_browser_login(
        &self,
        rp: &RustyPipe,
    ) -> Result<DeviceLoginPrompt, String> {
        let generation = self.login_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let code = rp
            .user_auth_get_code()
            .await
            .map_err(|e| format!("Failed to initiate Google browser login: {e}"))?;

        let prefilled_url = if code.verification_url.contains('?') {
            format!("{}&user_code={}", code.verification_url, code.user_code)
        } else {
            format!("{}?user_code={}", code.verification_url, code.user_code)
        };

        let poll_interval_secs = compute_next_poll_interval_secs(code.interval as u64, false);
        let prompt = DeviceLoginPrompt {
            user_code: code.user_code.clone(),
            verification_url: prefilled_url,
            expires_in_secs: code.expires_in,
            poll_interval_secs: poll_interval_secs as u32,
        };

        let mut pending = self.pending_code.lock().await;
        if self.login_generation.load(Ordering::SeqCst) != generation {
            return Err("Browser login was cancelled".into());
        }
        *pending = Some(PendingDeviceLogin {
            code,
            poll_interval_secs,
            next_poll_at: Instant::now() + Duration::from_secs(poll_interval_secs),
        });
        Ok(prompt)
    }

    /// Step 2: Poll once to check if the user finished clicking Allow in their default browser.
    pub async fn poll_login_once(
        &self,
        http: &Client,
        rp: &RustyPipe,
    ) -> Result<Option<AuthState>, String> {
        let generation = self.login_generation.load(Ordering::SeqCst);
        let mut pending_login = {
            let mut guard = self.pending_code.lock().await;
            let Some(existing) = guard.as_ref() else {
                return Ok(None);
            };
            if Instant::now() < existing.next_poll_at {
                return Ok(None);
            }
            guard.take().expect("checked Some above")
        };

        match rp.user_auth_login(&pending_login.code).await {
            Ok(true) => {
                if self.login_generation.load(Ordering::SeqCst) != generation {
                    let _ = rp.user_auth_logout().await;
                    return Ok(None);
                }
                let state = build_authenticated_state(http, rp).await;
                if self.login_generation.load(Ordering::SeqCst) != generation {
                    let _ = rp.user_auth_logout().await;
                    return Ok(None);
                }
                *self.state.lock().await = state.clone();
                Ok(Some(state))
            }
            Ok(false) => {
                pending_login.next_poll_at =
                    Instant::now() + Duration::from_secs(pending_login.poll_interval_secs);
                let mut pending = self.pending_code.lock().await;
                if self.login_generation.load(Ordering::SeqCst) == generation {
                    *pending = Some(pending_login);
                }
                Ok(None)
            }
            Err(e) => {
                if self.login_generation.load(Ordering::SeqCst) != generation {
                    return Ok(None);
                }
                let err_msg = e.to_string();
                if is_oauth_slow_down_error(&err_msg) {
                    pending_login.poll_interval_secs =
                        compute_next_poll_interval_secs(pending_login.poll_interval_secs, true);
                    pending_login.next_poll_at =
                        Instant::now() + Duration::from_secs(pending_login.poll_interval_secs);
                    tracing::warn!(
                        "Google OAuth device polling returned slow_down; backing off to {}s",
                        pending_login.poll_interval_secs
                    );
                    let mut pending = self.pending_code.lock().await;
                    if self.login_generation.load(Ordering::SeqCst) == generation {
                        *pending = Some(pending_login);
                    }
                    return Ok(None);
                }
                Err(format!("Browser login failed or expired: {err_msg}"))
            }
        }
    }

    pub async fn cancel_pending_login(&self) {
        let mut pending = self.pending_code.lock().await;
        self.login_generation.fetch_add(1, Ordering::SeqCst);
        *pending = None;
    }

    pub async fn logout(&self, rp: &RustyPipe) -> AuthState {
        {
            let mut pending = self.pending_code.lock().await;
            self.login_generation.fetch_add(1, Ordering::SeqCst);
            *pending = None;
        }
        *self.ytm_cookie.lock().await = None;
        self.cookie_store.clear();
        let _ = rp.user_auth_remove_cookie().await;
        let _ = rp.user_auth_logout().await;
        ChunkedSecretStore::os(KEYRING_CACHE_USER).delete();
        let _ = std::fs::remove_file(&self.fallback_file);
        self.purge_webview_profile_dir().await;
        let cleared = AuthState::default();
        *self.state.lock().await = cleared.clone();
        cleared
    }
}

/// Resolve the user's real Google / YouTube Music profile directly via `music.youtube.com/youtubei/v1/account/account_menu`
/// using `WEB_REMIX` + `SAPISIDHASH` cookie authentication.
pub async fn fetch_web_remix_profile(http: &Client, cookie: &str) -> Option<AuthState> {
    let headers = build_web_remix_auth_headers(cookie).ok()?;
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": YTM_WEB_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let resp = http
        .post("https://music.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false")
        .headers(headers)
        .json(&body)
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        tracing::warn!("WEB_REMIX account_menu returned HTTP {}", resp.status());
        return None;
    }

    let val: Value = resp.json().await.ok()?;
    parse_account_menu_profile(&val)
}

async fn build_authenticated_state(http: &Client, rp: &RustyPipe) -> AuthState {
    if let Ok(token) = rp.user_auth_access_token().await {
        if let Some(profile) = fetch_google_profile(http, &token).await {
            return profile;
        }
    }
    AuthState {
        is_logged_in: true,
        account_name: Some("Google Account".into()),
        account_handle: Some("Signed in via Default Browser".into()),
        avatar_url: None,
    }
}

const TV_USER_AGENT: &str = "Mozilla/5.0 (SMART-TV; Linux; Tizen 5.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/5.0 NativeTVAds Safari/538.1";
const TV_CLIENT_VERSION: &str = "7.20241211.14.00";

fn normalize_avatar_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.starts_with("//") {
        Some(format!("https:{trimmed}"))
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_json_text(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.get("simpleText").and_then(|t| t.as_str()) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(runs) = v.get("runs").and_then(|r| r.as_array()) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect();
        let trimmed = joined.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_profile_from_renderer(renderer: &Value) -> Option<AuthState> {
    let name = extract_json_text(renderer.get("accountName"))?;
    let handle = extract_json_text(renderer.get("channelHandle"))
        .or_else(|| extract_json_text(renderer.get("email")))
        .or_else(|| extract_json_text(renderer.get("accountByline")));
    let avatar = renderer
        .pointer("/accountPhoto/thumbnails")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .and_then(normalize_avatar_url);

    Some(AuthState {
        is_logged_in: true,
        account_name: Some(name),
        account_handle: handle,
        avatar_url: avatar,
    })
}

fn collect_account_renderers<'a>(
    val: &'a Value,
    headers: &mut Vec<&'a Value>,
    items: &mut Vec<&'a Value>,
) {
    match val {
        Value::Object(map) => {
            if let Some(h) = map.get("activeAccountHeaderRenderer") {
                headers.push(h);
            }
            if let Some(item) = map.get("accountItemRenderer") {
                items.push(item);
            }
            for child in map.values() {
                collect_account_renderers(child, headers, items);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_account_renderers(item, headers, items);
            }
        }
        _ => {}
    }
}

/// Resolve the user's real Google / YouTube display name, @handle, and avatar URL
/// using a 3-tier strategy tailored to YouTube TV OAuth (`youtube` scope):
/// 1. `TVHTML5` InnerTube `account/accounts_list` (primary Smart TV account picker endpoint)
/// 2. `TVHTML5` InnerTube `account/account_menu` (recursive renderer search)
/// 3. YouTube Data API v3 `channels?part=snippet&mine=true`
async fn fetch_google_profile(http: &Client, access_token: &str) -> Option<AuthState> {
    let tv_body = json!({
        "context": {
            "client": {
                "clientName": "TVHTML5",
                "clientVersion": TV_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        }
    });

    // 1. Primary: TVHTML5 InnerTube account/accounts_list
    if let Ok(resp) = http
        .post("https://www.youtube.com/youtubei/v1/account/accounts_list?prettyPrint=false")
        .header("User-Agent", TV_USER_AGENT)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/tv")
        .header("X-YouTube-Client-Name", "7")
        .header("X-YouTube-Client-Version", TV_CLIENT_VERSION)
        .json(&tv_body)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(parsed) = parse_accounts_list_profile(&val) {
                    return Some(parsed);
                }
            }
        }
    }

    // 2. Secondary: TVHTML5 InnerTube account/account_menu (recursive search)
    if let Ok(resp) = http
        .post("https://www.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false")
        .header("User-Agent", TV_USER_AGENT)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/tv")
        .header("X-YouTube-Client-Name", "7")
        .header("X-YouTube-Client-Version", TV_CLIENT_VERSION)
        .json(&tv_body)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(parsed) = parse_account_menu_profile(&val) {
                    return Some(parsed);
                }
            }
        }
    }

    // 3. Tertiary: Official YouTube Data API v3 channels?part=snippet&mine=true
    if let Ok(resp) = http
        .get("https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true")
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(parsed) = parse_data_api_channel_profile(&val) {
                    return Some(parsed);
                }
            }
        }
    }

    None
}

pub fn parse_accounts_list_profile(val: &Value) -> Option<AuthState> {
    let mut headers = Vec::new();
    let mut items = Vec::new();
    collect_account_renderers(val, &mut headers, &mut items);

    // Prefer the explicitly selected account in accounts_list
    if let Some(selected) = items
        .iter()
        .find(|item| item.get("isSelected").and_then(|v| v.as_bool()) == Some(true))
    {
        if let Some(prof) = extract_profile_from_renderer(selected) {
            return Some(prof);
        }
    }

    for header in headers {
        if let Some(prof) = extract_profile_from_renderer(header) {
            return Some(prof);
        }
    }
    for item in items {
        if let Some(prof) = extract_profile_from_renderer(item) {
            return Some(prof);
        }
    }
    None
}

pub fn parse_account_menu_profile(val: &Value) -> Option<AuthState> {
    let mut headers = Vec::new();
    let mut items = Vec::new();
    collect_account_renderers(val, &mut headers, &mut items);

    for header in headers {
        if let Some(prof) = extract_profile_from_renderer(header) {
            return Some(prof);
        }
    }
    parse_accounts_list_profile(val)
}

pub fn parse_data_api_channel_profile(val: &Value) -> Option<AuthState> {
    let snippet = val.pointer("/items/0/snippet")?;
    let name = snippet.get("title")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let handle = snippet
        .get("customUrl")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let avatar = snippet
        .pointer("/thumbnails/high/url")
        .or_else(|| snippet.pointer("/thumbnails/default/url"))
        .and_then(|v| v.as_str())
        .and_then(normalize_avatar_url);

    Some(AuthState {
        is_logged_in: true,
        account_name: Some(name),
        account_handle: handle,
        avatar_url: avatar,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockSecretStore {
        slot: Arc<std::sync::Mutex<Option<String>>>,
    }

    impl MockSecretStore {
        fn new() -> (Self, Arc<std::sync::Mutex<Option<String>>>) {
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

    struct TempCacheFile(PathBuf);

    impl TempCacheFile {
        fn unique(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "bragi-test-{label}-{}-{id}.json",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            Self(path)
        }

        fn path(&self) -> PathBuf {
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
    fn parses_tvhtml5_account_menu_profile() {
        let sample = json!({
            "actions": [{
                "openPopupAction": {
                    "popup": {
                        "multiPageMenuRenderer": {
                            "header": {
                                "activeAccountHeaderRenderer": {
                                    "accountName": { "simpleText": "Naufal" },
                                    "channelHandle": { "simpleText": "@naufal" },
                                    "accountPhoto": {
                                        "thumbnails": [{ "url": "https://yt3.ggpht.com/avatar.jpg" }]
                                    }
                                }
                            }
                        }
                    }
                }
            }]
        });
        let prof = parse_account_menu_profile(&sample).expect("profile");
        assert_eq!(prof.account_name.as_deref(), Some("Naufal"));
        assert_eq!(prof.account_handle.as_deref(), Some("@naufal"));
        assert_eq!(prof.avatar_url.as_deref(), Some("https://yt3.ggpht.com/avatar.jpg"));
    }

    #[test]
    fn parses_tvhtml5_accounts_list_selected_profile() {
        let sample = json!({
            "actions": [{
                "getMultiPageMenuAction": {
                    "menu": {
                        "multiPageMenuRenderer": {
                            "sections": [{
                                "accountSectionListRenderer": {
                                    "contents": [{
                                        "accountItemSectionRenderer": {
                                            "contents": [
                                                {
                                                    "accountItemRenderer": {
                                                        "accountName": { "simpleText": "Other Brand" },
                                                        "isSelected": false
                                                    }
                                                },
                                                {
                                                    "accountItemRenderer": {
                                                        "accountName": { "simpleText": "Naufal" },
                                                        "channelHandle": { "simpleText": "@naufal" },
                                                        "accountPhoto": {
                                                            "thumbnails": [{ "url": "//yt3.ggpht.com/selected.jpg" }]
                                                        },
                                                        "isSelected": true
                                                    }
                                                }
                                            ]
                                        }
                                    }]
                                }
                            }]
                        }
                    }
                }
            }]
        });
        let prof = parse_accounts_list_profile(&sample).expect("selected profile");
        assert_eq!(prof.account_name.as_deref(), Some("Naufal"));
        assert_eq!(prof.account_handle.as_deref(), Some("@naufal"));
        assert_eq!(
            prof.avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/selected.jpg")
        );
    }

    #[test]
    fn parses_data_api_channel_profile() {
        let sample = json!({
            "items": [{
                "snippet": {
                    "title": "Naufal Music",
                    "customUrl": "@naufalmusic",
                    "thumbnails": { "default": { "url": "https://example.com/a.jpg" } }
                }
            }]
        });
        let prof = parse_data_api_channel_profile(&sample).expect("profile");
        assert_eq!(prof.account_name.as_deref(), Some("Naufal Music"));
        assert_eq!(prof.account_handle.as_deref(), Some("@naufalmusic"));
    }

    #[tokio::test]
    async fn cancel_pending_login_advances_generation_and_clears_code() {
        let temp = TempCacheFile::unique("cancel-gen");
        let (store, _slot) = MockSecretStore::new();
        let mgr = AuthManager::new(temp.path(), std::env::temp_dir().join("bragi-test-webview"));

        let initial_generation = mgr.login_generation.load(Ordering::SeqCst);
        mgr.cancel_pending_login().await;
        let next_generation = mgr.login_generation.load(Ordering::SeqCst);

        assert_eq!(next_generation, initial_generation + 1);
        assert!(mgr.pending_code.lock().await.is_none());

        let http = Client::new();
        let rp = RustyPipe::builder()
            .storage(Box::new(SecureCacheStorage::with_secret_store(
                temp.path(),
                Box::new(store),
            )))
            .build()
            .expect("failed to construct test RustyPipe client");

        let poll_res = mgr
            .poll_login_once(&http, &rp)
            .await
            .expect("poll_login_once without pending code should not error");
        assert!(poll_res.is_none());
    }

    #[test]
    fn detects_oauth_slow_down_error_and_backs_off_interval() {
        assert!(is_oauth_slow_down_error(
            "auth error: unhandled OAuth error: slow_down: Forbidden"
        ));
        assert!(is_oauth_slow_down_error("SLOW_DOWN"));
        assert!(!is_oauth_slow_down_error("expired_token"));
        assert!(!is_oauth_slow_down_error("access_denied"));

        // Enforces minimum 5s interval
        assert_eq!(compute_next_poll_interval_secs(0, false), 5);
        assert_eq!(compute_next_poll_interval_secs(3, false), 5);
        assert_eq!(compute_next_poll_interval_secs(7, false), 7);

        // RFC 8628 §3.5: add 5s on slow_down, capped at 30s
        assert_eq!(compute_next_poll_interval_secs(5, true), 10);
        assert_eq!(compute_next_poll_interval_secs(10, true), 15);
        assert_eq!(compute_next_poll_interval_secs(28, true), 30);
        assert_eq!(compute_next_poll_interval_secs(30, true), 30);
    }

    #[test]
    fn parses_raw_cookie_curl_and_netscape_cookies_txt() {
        // Raw Cookie header
        let raw = "Cookie: SID=abc; SAPISID=sapi_123/xyz; HSID=def";
        let parsed = parse_cookie_input(raw).expect("raw cookie");
        assert_eq!(extract_sapisid(&parsed).as_deref(), Some("sapi_123/xyz"));

        // Pasted Copy as cURL
        let curl = "curl 'https://music.youtube.com/youtubei/v1/browse' -H 'cookie: SID=1; __Secure-3PAPISID=sec_sapi_999' -H 'origin: https://music.youtube.com'";
        let parsed_curl = parse_cookie_input(curl).expect("curl cookie");
        assert_eq!(
            extract_sapisid(&parsed_curl).as_deref(),
            Some("sec_sapi_999")
        );

        // Netscape cookies.txt
        let netscape = "\
# Netscape HTTP Cookie File
.example.com\tTRUE\t/\tTRUE\t1999999999\tOTHER\tignore
.youtube.com\tTRUE\t/\tTRUE\t1999999999\tSAPISID\tnetscape_sapi_42
music.youtube.com\tFALSE\t/\tTRUE\t1999999999\tSID\tnetscape_sid
";
        let parsed_ns = parse_cookie_input(netscape).expect("netscape cookies.txt");
        assert!(parsed_ns.contains("SAPISID=netscape_sapi_42"));
        assert!(parsed_ns.contains("SID=netscape_sid"));
        assert!(!parsed_ns.contains("OTHER=ignore"));

        // Rejects missing SAPISID
        assert!(parse_cookie_input("VISITOR_INFO1_LIVE=only_visitor").is_err());
        assert!(parse_cookie_input("   ").is_err());
    }

    #[test]
    fn parses_windows_curl_cmd_powershell_and_fetch_cookies() {
        // Windows Chrome/Edge "Copy as cURL (cmd)" with caret escaping and line continuations
        let curl_cmd = "curl ^\"https://music.youtube.com/youtubei/v1/browse^\" ^\r\n  -H ^\"cookie: SID=win_sid; SAPISID=win^_sapi/123^&x^\" ^\r\n  -H ^\"origin: https://music.youtube.com^\"";
        let parsed_cmd = parse_cookie_input(curl_cmd).expect("curl cmd");
        assert_eq!(extract_sapisid(&parsed_cmd).as_deref(), Some("win_sapi/123&x"));
        assert!(parsed_cmd.contains("SID=win_sid"));

        // Windows Chrome/Edge "Copy as PowerShell"
        let ps = r#"
$session = New-Object Microsoft.PowerShell.Commands.WebRequestSession
$session.Cookies.Add((New-Object System.Net.Cookie("SID", "ps_sid_val", "/", ".youtube.com")))
$session.Cookies.Add((New-Object System.Net.Cookie("SAPISID", "ps_sapi_777/abc", "/", ".youtube.com")))
Invoke-WebRequest -UseBasicParsing -Uri "https://music.youtube.com/youtubei/v1/browse" -WebSession $session
"#;
        let parsed_ps = parse_cookie_input(ps).expect("powershell");
        assert_eq!(extract_sapisid(&parsed_ps).as_deref(), Some("ps_sapi_777/abc"));
        assert!(parsed_ps.contains("SID=ps_sid_val"));

        // Browser "Copy as fetch"
        let fetch_js = r#"
fetch("https://music.youtube.com/youtubei/v1/browse", {
  "headers": {
    "accept": "*/*",
    "cookie": "SID=fetch_sid; __Secure-3PAPISID=fetch_sapi_888"
  },
  "method": "POST"
});
"#;
        let parsed_fetch = parse_cookie_input(fetch_js).expect("fetch");
        assert_eq!(extract_sapisid(&parsed_fetch).as_deref(), Some("fetch_sapi_888"));
        assert!(parsed_fetch.contains("SID=fetch_sid"));
    }

    #[test]
    fn computes_rfc_sapisidhash_header() {
        let cookie = "SID=foo; SAPISID=test_sapisid_value";
        let header =
            build_sapisidhash_header(cookie, "https://music.youtube.com", 1_700_000_000)
                .expect("sapisidhash");
        assert!(header.starts_with("SAPISIDHASH 1700000000_"));
        let hex_part = header.split('_').nth(1).unwrap();
        assert_eq!(hex_part.len(), 40);
        assert!(hex_part.chars().all(|c| c.is_ascii_hexdigit()));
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

    #[test]
    fn compacts_and_deduplicates_ytm_auth_cookies() {
        let bloated = "PREF=tz=Asia.Jakarta; YSC=bloat123; VISITOR_PRIVACY_METADATA=huge_junk; SID=old_sid; SAPISID=keep_sapi; SID=new_sid; __Secure-3PSID=keep_3psid; EXTRA_TRACKER=999";
        let compact = compact_ytm_cookie(bloated);
        assert!(!compact.contains("PREF="));
        assert!(!compact.contains("YSC="));
        assert!(!compact.contains("VISITOR_PRIVACY_METADATA="));
        assert!(!compact.contains("EXTRA_TRACKER="));
        assert!(!compact.contains("SID=old_sid"));
        assert!(compact.contains("SID=new_sid"));
        assert!(compact.contains("SAPISID=keep_sapi"));
        assert!(compact.contains("__Secure-3PSID=keep_3psid"));
    }

    #[test]
    fn allows_only_google_and_youtube_https_login_urls() {
        let allowed = [
            "about:blank",
            "https://accounts.google.com/ServiceLogin?service=youtube",
            "https://music.youtube.com/",
            "https://www.youtube.com/signin",
            "https://youtube.com/",
            "https://myaccount.google.com/security",
            "https://gds.google.com/web/chip",
            "https://ssl.gstatic.com/accounts/ui/logo.png",
            "https://lh3.googleusercontent.com/a/default",
            "https://ACCOUNTS.GOOGLE.COM/v3/signin",
        ];
        for raw in allowed {
            let parsed = url::Url::parse(raw).expect("valid allowed url");
            assert!(
                is_allowed_login_navigation_url(&parsed),
                "expected allowed URL: {raw}"
            );
        }

        let rejected = [
            "http://accounts.google.com/",
            "http://music.youtube.com/",
            "https://evil.example.com/accounts.google.com",
            "https://evilgoogle.com/",
            "https://.google.com/",
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "data:text/html,<script>alert(1)</script>",
        ];
        for raw in rejected {
            let parsed = url::Url::parse(raw).expect("valid rejected url");
            assert!(
                !is_allowed_login_navigation_url(&parsed),
                "expected rejected URL: {raw}"
            );
        }
    }

    #[tokio::test]
    async fn purges_ephemeral_webview_profile_directory() {
        let unique = format!(
            "bragi-test-webview-purge-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let nested = dir.join("EBWebView").join("Default").join("Network");
        std::fs::create_dir_all(&nested).expect("create temp webview profile tree");
        std::fs::write(nested.join("Cookies"), b"dummy-sqlite-cookies")
            .expect("write dummy cookie file");
        std::fs::write(dir.join("Local State"), b"{}").expect("write dummy state file");
        assert!(dir.exists());

        purge_dir_with_retry(&dir).await;
        assert!(!dir.exists(), "ephemeral webview profile dir should be purged");
    }
}
