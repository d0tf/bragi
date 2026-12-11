mod ambient;
mod browse;
mod parsers;
mod resolver;

pub use ambient::{
    clean_mv_search_title, extract_next_counterpart_video_id, parse_innertube_player_video_streams,
    resolve_ambient_video_stream,
};
pub use browse::{
    build_like_request_body, fetch_home_shelves, fetch_library, fetch_radio_up_next,
    fetch_track_metadata, get_collection, search_collections, search_tracks, set_track_like,
};
pub use parsers::{
    clean_ytm_track_subtitle, dedupe_artist_tracks, dedupe_radio_candidates,
    extract_next_radio_tracks, extract_tv_playlists, extract_tv_tracks,
    extract_web_remix_continuation, extract_web_remix_playlists, extract_web_remix_tracks,
    is_duplicate_track, parse_data_api_playlist_items,
};
pub use resolver::{
    parse_innertube_player_audio_streams, pick_preferred_stream, resolve_audio_streams,
};

use crate::models::{ShelfItem, TrackItem};
use rustypipe::model::Thumbnail;
use serde_json::Value;

const YTM_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YTM_NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?prettyPrint=false";
const YTM_LIKE_URL: &str = "https://music.youtube.com/youtubei/v1/like/like?prettyPrint=false";
const YTM_REMOVE_LIKE_URL: &str =
    "https://music.youtube.com/youtubei/v1/like/removelike?prettyPrint=false";
const TV_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
const YT_PLAYER_GAPIS_URL: &str =
    "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false";
const YT_VISITOR_ID_URL: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const YT_DATA_API_BASE: &str = "https://www.googleapis.com/youtube/v3";

const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";
const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const IOS_UA: &str =
    "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

pub fn validate_yt_dlp_path(custom_path: &str) -> Result<String, String> {
    if custom_path.chars().any(|c| c.is_control()) {
        return Err("yt-dlp path must not contain control characters".into());
    }
    let trimmed = custom_path.trim();
    if trimmed.is_empty() {
        return Ok("yt-dlp".to_string());
    }
    if trimmed.starts_with(r"\\")
        || trimmed.starts_with("//")
        || trimmed.starts_with(r"\/")
        || trimmed.starts_with(r"/\")
    {
        return Err("Custom yt-dlp path must be a local path, not a network or device path".into());
    }
    let path = std::path::Path::new(trimmed);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Custom yt-dlp path must not contain parent directory traversal".into());
    }
    if trimmed.contains('\\') || trimmed.contains('/') || trimmed.contains(':') {
        let bytes = trimmed.as_bytes();
        let is_windows_drive_abs = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/');
        let has_disallowed_colon = trimmed
            .match_indices(':')
            .any(|(i, _)| !(is_windows_drive_abs && i == 1));
        let is_posix_abs = !cfg!(windows) && trimmed.starts_with('/');
        if has_disallowed_colon || (!is_windows_drive_abs && !is_posix_abs) {
            return Err(
                "Custom yt-dlp path must be an absolute local path or executable name".into(),
            );
        }
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), None | Some("exe")) {
        return Err("Custom yt-dlp path must point to a yt-dlp executable".into());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    match stem.as_deref() {
        Some("yt-dlp") | Some("yt-dlp_x86") => Ok(trimmed.to_string()),
        _ => Err("Custom yt-dlp path must point to a yt-dlp executable".into()),
    }
}

/// Resolve a bare executable name (`yt-dlp`, `yt-dlp.exe`, `yt-dlp_x86`, `yt-dlp_x86.exe`)
/// strictly from absolute directories listed in `path_env`, skipping empty or relative entries
/// (such as `.`) so Windows `CreateProcessW` never falls back to searching the current working
/// directory.
pub(crate) fn find_executable_in_path_env(
    bin_name: &str,
    path_env: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    if bin_name.is_empty()
        || std::path::Path::new(bin_name).has_root()
        || bin_name.contains('/')
        || bin_name.contains('\\')
    {
        return None;
    }
    let path_env = path_env?;
    let candidates: Vec<String> = if cfg!(windows) {
        if bin_name.to_ascii_lowercase().ends_with(".exe") {
            vec![bin_name.to_string()]
        } else {
            vec![format!("{bin_name}.exe"), bin_name.to_string()]
        }
    } else {
        vec![bin_name.to_string()]
    };

    for dir in std::env::split_paths(path_env) {
        // Reject empty or relative PATH entries (e.g. `.` or `.\bin`) to prevent CWD hijacking.
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            continue;
        }
        for cand in &candidates {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Convert a `validate_yt_dlp_path`-approved value into a concrete executable file path.
pub(crate) fn resolve_yt_dlp_executable(validated: &str) -> Result<std::path::PathBuf, String> {
    let p = std::path::Path::new(validated);
    if p.is_absolute() {
        if p.is_file() {
            Ok(p.to_path_buf())
        } else {
            Err("Configured yt-dlp executable was not found".into())
        }
    } else {
        find_executable_in_path_env(validated, std::env::var_os("PATH").as_deref())
            .ok_or_else(|| "yt-dlp executable not found in PATH".to_string())
    }
}

pub fn is_valid_https_stream_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && crate::plugins::sponsorblock::is_public_url_host(parsed.host())
}

pub const MAX_SAFE_HTTP_REDIRECTS: usize = 5;

/// Redirect policy that permits legitimate public HTTPS CDN hops (such as
/// `googlevideo.com` 302 redirects) up to `MAX_SAFE_HTTP_REDIRECTS`, while
/// blocking HTTP downgrades, embedded credentials, and redirects to loopback
/// or private/link-local hosts.
pub fn build_safe_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_SAFE_HTTP_REDIRECTS {
            return attempt.error("too many HTTP redirects");
        }
        if !is_valid_https_stream_url(attempt.url().as_str()) {
            return attempt.error("blocked redirect to disallowed host or scheme");
        }
        attempt.follow()
    })
}

/// Maximum JSON payload accepted from YouTube InnerTube and Google Data API endpoints (8 MiB).
pub(crate) const MAX_INNERTUBE_JSON_BYTES: usize = 8 * 1024 * 1024;
const MAX_INITIAL_JSON_PREALLOC_BYTES: usize = 256 * 1024;

/// Read and deserialize a JSON `Value` from a `reqwest::Response` while enforcing a strict
/// byte ceiling and bounded initial heap pre-allocation.
pub(crate) async fn read_bounded_json_value(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Value, String> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(format!("JSON response exceeded {max_bytes} byte limit"));
    }

    let initial_cap = resp
        .content_length()
        .map(|len| {
            usize::try_from(len)
                .unwrap_or(MAX_INITIAL_JSON_PREALLOC_BYTES)
                .min(max_bytes)
                .min(MAX_INITIAL_JSON_PREALLOC_BYTES)
        })
        .unwrap_or_else(|| max_bytes.min(16 * 1024));
    let mut body = Vec::with_capacity(initial_cap);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("response read error: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("JSON response exceeded {max_bytes} byte limit"));
        }
        body.extend_from_slice(&chunk);
    }

    serde_json::from_slice::<Value>(&body).map_err(|e| format!("JSON parse error: {e}"))
}

pub fn is_valid_youtube_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn is_allowed_artwork_host(host: &str) -> bool {
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    lower == "googleusercontent.com"
        || lower.ends_with(".googleusercontent.com")
        || lower == "ggpht.com"
        || lower.ends_with(".ggpht.com")
        || lower == "ytimg.com"
        || lower.ends_with(".ytimg.com")
}

pub fn sanitize_artwork_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let candidate = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return None;
    }
    let Some(url::Host::Domain(domain)) = parsed.host() else {
        return None;
    };
    if !is_allowed_artwork_host(domain) {
        return None;
    }
    Some(parsed.into())
}

pub fn normalize_thumbnail_url(url: &str) -> String {
    sanitize_artwork_url(url).unwrap_or_default()
}

fn best_thumbnail(thumbs: &[Thumbnail]) -> String {
    thumbs
        .iter()
        .max_by_key(|t| t.width)
        .map(|t| normalize_thumbnail_url(&t.url))
        .unwrap_or_default()
}

fn best_json_thumbnail(val: &Value) -> String {
    val.as_array()
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(normalize_thumbnail_url)
        .unwrap_or_default()
}

fn extract_text(val: Option<&Value>) -> String {
    let Some(v) = val else {
        return String::new();
    };
    if let Some(s) = v.get("simpleText").and_then(|t| t.as_str()) {
        return s.trim().to_string();
    }
    if let Some(runs) = v.get("runs").and_then(|r| r.as_array()) {
        return runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect::<String>()
            .trim()
            .to_string();
    }
    String::new()
}

fn extract_artist_id_from_runs(runs: Option<&[Value]>) -> Option<String> {
    let runs = runs?;
    for r in runs {
        if let Some(bid) = r
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
        {
            if bid.starts_with("UC") && is_valid_youtube_id(bid) {
                return Some(bid.to_string());
            }
        }
    }
    None
}

fn parse_duration_text(text: &str) -> u32 {
    let parts: Vec<u32> = text
        .trim()
        .split(':')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => m.saturating_mul(60).saturating_add(*s),
        [h, m, s] => h
            .saturating_mul(3600)
            .saturating_add(m.saturating_mul(60))
            .saturating_add(*s),
        _ => 0,
    }
}

fn parse_iso8601_duration(iso: &str) -> u32 {
    // Parses YouTube Data API v3 durations like "PT3M42S" or "PT1H2M5S"
    let s = iso.trim().strip_prefix("PT").unwrap_or("");
    let mut num = 0u32;
    let mut total = 0u32;
    for ch in s.chars() {
        if let Some(d) = ch.to_digit(10) {
            num = num.saturating_mul(10).saturating_add(d);
        } else {
            match ch {
                'H' => total = total.saturating_add(num.saturating_mul(3600)),
                'M' => total = total.saturating_add(num.saturating_mul(60)),
                'S' => total = total.saturating_add(num),
                _ => {}
            }
            num = 0;
        }
    }
    total
}

fn map_rp_track(t: &rustypipe::model::TrackItem) -> TrackItem {
    let artist = if !t.artists.is_empty() {
        t.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        "Unknown Artist".into()
    };

    let thumb = best_thumbnail(&t.cover);
    TrackItem {
        video_id: t.id.clone(),
        title: t.name.clone(),
        artist,
        artist_id: t.artist_id.clone(),
        album: t.album.as_ref().map(|a| a.name.clone()),
        album_id: t.album.as_ref().map(|a| a.id.clone()),
        duration_secs: t.duration.unwrap_or(0),
        thumbnail_url: if thumb.is_empty() && !t.id.is_empty() {
            format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", t.id)
        } else {
            thumb
        },
    }
}

fn track_to_shelf_item(t: &TrackItem) -> ShelfItem {
    ShelfItem {
        id: t.video_id.clone(),
        title: t.title.clone(),
        subtitle: clean_ytm_track_subtitle(&t.artist),
        thumbnail_url: t.thumbnail_url.clone(),
        kind: "track".into(),
        video_id: Some(t.video_id.clone()),
        duration_secs: Some(t.duration_secs),
        artist_id: t.artist_id.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_yt_dlp_path_allows_default_and_named_binary_only() {
        assert_eq!(validate_yt_dlp_path("").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp").unwrap(), "yt-dlp");
        assert_eq!(
            validate_yt_dlp_path(r"C:\tools\yt-dlp.exe").unwrap(),
            r"C:\tools\yt-dlp.exe"
        );
        assert_eq!(
            validate_yt_dlp_path(r"C:\tools\yt-dlp_x86.exe").unwrap(),
            r"C:\tools\yt-dlp_x86.exe"
        );

        assert!(validate_yt_dlp_path("cmd.exe").is_err());
        assert!(validate_yt_dlp_path(r"C:\Windows\System32\powershell.exe").is_err());
        assert!(validate_yt_dlp_path("yt-dlp\n--exec").is_err());
    }

    #[test]
    fn rejects_script_extensions_in_yt_dlp_path() {
        assert_eq!(validate_yt_dlp_path("").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp.exe").unwrap(), "yt-dlp.exe");
        assert_eq!(
            validate_yt_dlp_path(r"C:\Tools\yt-dlp_x86.exe").unwrap(),
            r"C:\Tools\yt-dlp_x86.exe"
        );

        assert!(validate_yt_dlp_path(r"C:\tools\yt-dlp.bat").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.cmd").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.ps1").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.vbs").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.js").is_err());
        assert!(validate_yt_dlp_path("yt-dlp.com").is_err());
    }

    #[test]
    fn is_valid_youtube_id_rejects_query_injection() {
        assert!(is_valid_youtube_id("PL12345_abc-XYZ"));
        assert!(is_valid_youtube_id("LM"));
        assert!(is_valid_youtube_id("dQw4w9WgXcQ"));

        assert!(!is_valid_youtube_id(""));
        assert!(!is_valid_youtube_id("LM&mine=true"));
        assert!(!is_valid_youtube_id("../etc"));
        assert!(!is_valid_youtube_id("id with spaces"));
        assert!(!is_valid_youtube_id(&"a".repeat(65)));
    }

    #[test]
    fn rejects_unc_device_and_relative_traversal_yt_dlp_paths() {
        assert_eq!(validate_yt_dlp_path("").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp").unwrap(), "yt-dlp");
        assert_eq!(validate_yt_dlp_path("yt-dlp.exe").unwrap(), "yt-dlp.exe");
        assert_eq!(
            validate_yt_dlp_path(r"C:\Program Files\yt-dlp\yt-dlp.exe").unwrap(),
            r"C:\Program Files\yt-dlp\yt-dlp.exe"
        );
        #[cfg(not(windows))]
        assert_eq!(
            validate_yt_dlp_path("/usr/local/bin/yt-dlp").unwrap(),
            "/usr/local/bin/yt-dlp"
        );
        #[cfg(windows)]
        {
            assert!(validate_yt_dlp_path("/yt-dlp.exe").is_err());
            assert!(validate_yt_dlp_path("/usr/local/bin/yt-dlp").is_err());
        }

        let rejected = [
            r"\\attacker\share\yt-dlp.exe",
            "//attacker/share/yt-dlp.exe",
            r"\\?\C:\tools\yt-dlp.exe",
            r"\\.\pipe\yt-dlp.exe",
            r"..\yt-dlp.exe",
            r".\yt-dlp.exe",
            r"C:\tools\..\evil\yt-dlp.exe",
            "C:yt-dlp.exe",
            r"tools\yt-dlp.exe",
            r"C:\tools\yt-dlp.exe:stream",
            "yt-dlp.exe:stream",
        ];
        for path in rejected {
            assert!(
                validate_yt_dlp_path(path).is_err(),
                "expected rejected yt-dlp path: {path}"
            );
        }
    }

    #[test]
    fn validates_https_public_stream_urls_only() {
        assert!(is_valid_https_stream_url(
            "https://rr1.googlevideo.com/videoplayback?id=1"
        ));
        assert!(is_valid_https_stream_url("https://cdn.example/251"));

        let rejected = [
            "http://rr1.googlevideo.com/videoplayback",
            "file:///C:/audio.webm",
            "https://127.0.0.1/stream",
            "https://100.64.0.1/stream",
            "https://user:pass@rr1.googlevideo.com/stream",
            "",
        ];
        for raw in rejected {
            assert!(
                !is_valid_https_stream_url(raw),
                "expected rejected stream URL: {raw}"
            );
        }
    }

    #[test]
    fn sanitize_artwork_url_allows_only_https_google_yt_cdn_hosts() {
        assert_eq!(
            sanitize_artwork_url("https://lh3.googleusercontent.com/cover.jpg").as_deref(),
            Some("https://lh3.googleusercontent.com/cover.jpg")
        );
        assert_eq!(
            sanitize_artwork_url("https://yt3.ggpht.com/avatar.jpg").as_deref(),
            Some("https://yt3.ggpht.com/avatar.jpg")
        );
        assert_eq!(
            sanitize_artwork_url("https://i.ytimg.com/vi/abc/hqdefault.jpg").as_deref(),
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg")
        );
        assert_eq!(
            sanitize_artwork_url("  //yt3.ggpht.com/avatar.jpg  ").as_deref(),
            Some("https://yt3.ggpht.com/avatar.jpg")
        );

        for rejected in [
            "",
            "   ",
            "https://example.com/a.jpg",
            "https://evilgoogleusercontent.com/a.jpg",
            "https://googleusercontent.com.evil.com/a.jpg",
            "https://lh3.googleusercontent.com:8443/a.jpg",
            "https://user:pass@i.ytimg.com/a.jpg",
            "http://i.ytimg.com/a.jpg",
            "data:image/svg+xml,<svg/>",
            "https://127.0.0.1/a.jpg",
            "https://i.ytimg.com/a\n.jpg",
            "https://i.ytimg.com/a\x00.jpg",
        ] {
            assert_eq!(
                sanitize_artwork_url(rejected),
                None,
                "expected rejection for {rejected}"
            );
        }
    }

    #[test]
    fn normalizes_protocol_relative_thumbnail_urls() {
        assert_eq!(
            normalize_thumbnail_url("//lh3.googleusercontent.com/cover.jpg"),
            "https://lh3.googleusercontent.com/cover.jpg"
        );
        assert_eq!(
            normalize_thumbnail_url("https://i.ytimg.com/vi/abc/hqdefault.jpg"),
            "https://i.ytimg.com/vi/abc/hqdefault.jpg"
        );
        assert_eq!(normalize_thumbnail_url("https://example.com/a.jpg"), "");
        assert_eq!(normalize_thumbnail_url("   "), "");
    }

    #[tokio::test]
    async fn safe_redirect_policy_blocks_http_downgrade_and_loopback_redirects() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let hits = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind redirect test listener");
        let addr = listener.local_addr().expect("listener addr");

        let hits_srv = Arc::clone(&hits);
        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut req_buf = Vec::with_capacity(512);
                let mut chunk = [0u8; 512];
                loop {
                    let n = match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    req_buf.extend_from_slice(&chunk[..n]);
                    if req_buf.windows(4).any(|w| w == b"\r\n\r\n") || req_buf.len() > 4096 {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&req_buf);
                let location = if req.starts_with("GET /to-http ") {
                    "http://example.com/audio.webm"
                } else {
                    "https://127.0.0.1/secret"
                };
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(build_safe_redirect_policy())
            .build()
            .expect("build client with safe redirect policy");

        let http_err = client
            .get(format!("http://{addr}/to-http"))
            .send()
            .await
            .expect_err("expected HTTP downgrade redirect to be blocked");
        assert!(
            http_err.is_redirect(),
            "expected redirect error for HTTP downgrade, got: {http_err:?}"
        );

        let loopback_err = client
            .get(format!("http://{addr}/to-loopback"))
            .send()
            .await
            .expect_err("expected loopback redirect to be blocked");
        assert!(
            loopback_err.is_redirect(),
            "expected redirect error for loopback redirect, got: {loopback_err:?}"
        );

        assert_eq!(hits.load(Ordering::SeqCst), 2);
        server.abort();
    }

    #[test]
    fn find_executable_in_path_env_skips_relative_entries_and_resolves_absolute_dir() {
        use std::path::PathBuf;

        let unique = format!(
            "bragi-yt-dlp-path-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let temp_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&temp_dir).expect("create temp test dir");

        let bin_filename = if cfg!(windows) {
            "yt-dlp.exe"
        } else {
            "yt-dlp"
        };
        let expected_bin = temp_dir.join(bin_filename);
        std::fs::write(&expected_bin, b"dummy").expect("write dummy yt-dlp binary");

        let path_with_abs =
            std::env::join_paths([PathBuf::from("."), PathBuf::from(""), temp_dir.clone()])
                .expect("join synthetic PATH");
        let resolved = find_executable_in_path_env("yt-dlp", Some(path_with_abs.as_os_str()));

        let path_only_relative = std::env::join_paths([PathBuf::from("."), PathBuf::from("")])
            .expect("join relative-only PATH");
        let rejected = find_executable_in_path_env("yt-dlp", Some(path_only_relative.as_os_str()));

        let rooted_rejected =
            find_executable_in_path_env("/yt-dlp.exe", Some(path_with_abs.as_os_str()));
        let slash_rejected =
            find_executable_in_path_env("sub/yt-dlp", Some(path_with_abs.as_os_str()));
        let backslash_rejected =
            find_executable_in_path_env(r"\yt-dlp.exe", Some(path_with_abs.as_os_str()));
        let empty_rejected = find_executable_in_path_env("", Some(path_with_abs.as_os_str()));

        let _ = std::fs::remove_dir_all(&temp_dir);

        assert_eq!(resolved.as_deref(), Some(expected_bin.as_path()));
        assert_eq!(rejected, None);
        assert_eq!(rooted_rejected, None);
        assert_eq!(slash_rejected, None);
        assert_eq!(backslash_rejected, None);
        assert_eq!(empty_rejected, None);
    }

    #[test]
    fn duration_parsers_saturate_on_extreme_inputs_without_panicking() {
        assert_eq!(parse_duration_text("3:42"), 222);
        assert_eq!(parse_duration_text("1:02:05"), 3725);
        assert_eq!(parse_iso8601_duration("PT3M42S"), 222);
        assert_eq!(parse_iso8601_duration("PT1H2M5S"), 3725);

        assert_eq!(parse_duration_text("4294967295:59"), u32::MAX);
        assert_eq!(parse_duration_text("4294967295:4294967295:59"), u32::MAX);
        assert_eq!(parse_iso8601_duration("PT999999999999H999M99S"), u32::MAX);
    }

    #[tokio::test]
    async fn read_bounded_json_value_accepts_valid_and_rejects_oversized_or_malformed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind bounded json test listener");
        let addr = listener.local_addr().expect("listener addr");

        let oversized_body = format!(r#"{{"pad":"{}"}}"#, "a".repeat(190));
        assert_eq!(oversized_body.len(), 200);

        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut req_buf = Vec::with_capacity(512);
                let mut chunk = [0u8; 512];
                loop {
                    let n = match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    req_buf.extend_from_slice(&chunk[..n]);
                    if req_buf.windows(4).any(|w| w == b"\r\n\r\n") || req_buf.len() > 4096 {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&req_buf);
                let resp = if req.starts_with("GET /ok ") {
                    let body = r#"{"ok":true}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else if req.starts_with("GET /too-large-cl ") {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{oversized_body}",
                        oversized_body.len()
                    )
                } else if req.starts_with("GET /too-large-stream ") {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{oversized_body}"
                    )
                } else {
                    let body = "not-json";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build loopback client");

        let ok_resp = client
            .get(format!("http://{addr}/ok"))
            .send()
            .await
            .expect("send /ok");
        let ok_val = read_bounded_json_value(ok_resp, 64)
            .await
            .expect("valid small JSON should succeed");
        assert_eq!(ok_val["ok"], true);

        let cl_resp = client
            .get(format!("http://{addr}/too-large-cl"))
            .send()
            .await
            .expect("send /too-large-cl");
        let cl_err = read_bounded_json_value(cl_resp, 64)
            .await
            .expect_err("oversized Content-Length should fail");
        assert!(cl_err.contains("exceeded"), "unexpected error: {cl_err}");

        let stream_resp = client
            .get(format!("http://{addr}/too-large-stream"))
            .send()
            .await
            .expect("send /too-large-stream");
        let stream_err = read_bounded_json_value(stream_resp, 64)
            .await
            .expect_err("oversized streamed body should fail");
        assert!(
            stream_err.contains("exceeded"),
            "unexpected error: {stream_err}"
        );

        let bad_resp = client
            .get(format!("http://{addr}/bad-json"))
            .send()
            .await
            .expect("send /bad-json");
        let bad_err = read_bounded_json_value(bad_resp, 64)
            .await
            .expect_err("malformed JSON should fail");
        assert!(
            bad_err.contains("JSON parse error"),
            "unexpected error: {bad_err}"
        );

        server.abort();
    }
}
