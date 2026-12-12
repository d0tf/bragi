use crate::state::SharedAppState;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::UpdaterExt;

const MAX_RELEASE_NOTES_CHARS: usize = 2_000;
const UPDATER_CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const UPDATER_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_UPDATE_DOWNLOAD_BYTES: usize = 128 * 1024 * 1024;

static UPDATE_INSTALL_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static UPDATER_HTTP: OnceLock<reqwest::Client> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateCheckResult {
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateProgressEvent {
    pub downloaded: u64,
    pub total: Option<u64>,
}

struct InstallGuard<'a> {
    in_progress: &'a AtomicBool,
    quitting: &'a AtomicBool,
    reset_quitting_on_drop: bool,
}

impl<'a> InstallGuard<'a> {
    fn acquire_with(in_progress: &'a AtomicBool, quitting: &'a AtomicBool) -> Result<Self, String> {
        if in_progress
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("An update installation is already in progress.".to_string());
        }
        Ok(Self {
            in_progress,
            quitting,
            reset_quitting_on_drop: false,
        })
    }

    fn acquire(state: &'a SharedAppState) -> Result<Self, String> {
        Self::acquire_with(&UPDATE_INSTALL_IN_PROGRESS, &state.quitting)
    }

    fn arm_quitting(&mut self) {
        self.quitting.store(true, Ordering::Release);
        self.reset_quitting_on_drop = true;
    }

    fn commit(mut self) {
        // Keep quitting = true so the app exits cleanly for installer relaunch.
        self.reset_quitting_on_drop = false;
    }
}

impl Drop for InstallGuard<'_> {
    fn drop(&mut self) {
        if self.reset_quitting_on_drop {
            self.quitting.store(false, Ordering::Release);
        }
        self.in_progress.store(false, Ordering::Release);
    }
}

fn sanitize_release_notes(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut iter = trimmed.chars();
    let collected: String = iter.by_ref().take(MAX_RELEASE_NOTES_CHARS).collect();
    if iter.next().is_some() {
        Some(format!("{collected}…"))
    } else {
        Some(collected)
    }
}

fn format_updater_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("404") || lower.contains("not found") {
        "No published update feed is available yet.".to_string()
    } else if lower.contains("dns")
        || lower.contains("connect")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("network")
    {
        "Could not reach GitHub Releases. Check your internet connection and try again.".to_string()
    } else if lower.contains("signature")
        || lower.contains("pubkey")
        || lower.contains("signed version")
        || lower.contains("signed for version")
        || lower.contains("requiresignedversion")
    {
        "Update signature verification failed. Installation was aborted for safety.".to_string()
    } else {
        format!("Update check failed: {}", raw.trim())
    }
}

fn validate_update_download_url(url: &url::Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err("Update download URL must use HTTPS.".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Update download URL must not contain credentials.".to_string());
    }
    if url.port().is_some() {
        return Err("Update download URL must not specify a custom port.".to_string());
    }
    let Some(raw_host) = url.host_str() else {
        return Err("Update download URL is missing a valid host.".to_string());
    };
    let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
    match host.as_str() {
        "github.com" => {
            if url.path().starts_with("/d0tf/bragi/releases/") {
                Ok(())
            } else {
                Err(
                    "Update download URL on github.com must target /d0tf/bragi/releases/."
                        .to_string(),
                )
            }
        }
        "objects.githubusercontent.com" | "release-assets.githubusercontent.com" => Ok(()),
        _ => Err(format!(
            "Update download host `{host}` is not an allowed GitHub release host."
        )),
    }
}

fn build_updater_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= crate::ytm::MAX_SAFE_HTTP_REDIRECTS {
            return attempt.error("too many HTTP redirects during update download");
        }
        if let Err(reason) = validate_update_download_url(attempt.url()) {
            return attempt.error(reason);
        }
        attempt.follow()
    })
}

fn updater_http_client() -> &'static reqwest::Client {
    UPDATER_HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .dns_resolver(Arc::new(crate::plugins::sponsorblock::PublicIpDnsResolver))
            .redirect(build_updater_redirect_policy())
            .build()
            .expect("failed to build updater HTTP client")
    })
}

async fn download_update_bytes_bounded<F>(
    http: &reqwest::Client,
    url: &url::Url,
    max_bytes: usize,
    timeout: Duration,
    mut on_progress: F,
) -> Result<Vec<u8>, String>
where
    F: FnMut(u64, Option<u64>),
{
    let mut resp = http
        .get(url.as_str())
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| format!("Failed to download update: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Update download failed with HTTP status {}.",
            resp.status()
        ));
    }

    let content_len = resp.content_length();
    if let Some(len) = content_len
        && len > max_bytes as u64
    {
        return Err(format!(
            "Update payload ({len} bytes) exceeds maximum allowed size ({max_bytes} bytes)."
        ));
    }

    let initial_cap = content_len
        .map(|l| (l as usize).min(max_bytes).min(1024 * 1024))
        .unwrap_or(64 * 1024);
    let mut buf = Vec::with_capacity(initial_cap);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed while reading update stream: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "Update payload exceeded maximum allowed size ({max_bytes} bytes)."
            ));
        }
        buf.extend_from_slice(&chunk);
        on_progress(buf.len() as u64, content_len);
    }

    if buf.is_empty() {
        return Err("Update download returned an empty payload.".to_string());
    }

    Ok(buf)
}

#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<UpdateCheckResult, String> {
    let current_version = app.package_info().version.to_string();
    let updater = app
        .updater_builder()
        .timeout(UPDATER_CHECK_TIMEOUT)
        .build()
        .map_err(|e| format_updater_error(&e.to_string()))?;

    match updater.check().await {
        Ok(Some(update)) => Ok(UpdateCheckResult {
            available: true,
            current_version,
            version: Some(update.version.clone()),
            notes: sanitize_release_notes(update.body.as_deref()),
            pub_date: update.date.map(|d| d.to_string()),
        }),
        Ok(None) => Ok(UpdateCheckResult {
            available: false,
            current_version,
            version: None,
            notes: None,
            pub_date: None,
        }),
        Err(err) => {
            tracing::warn!("Auto-updater check failed: {err}");
            Err(format_updater_error(&err.to_string()))
        }
    }
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let mut guard = InstallGuard::acquire(&state)?;

    let app_exit = app.clone();
    let state_exit = Arc::clone(state.inner());
    let updater = app
        .updater_builder()
        .timeout(UPDATER_CHECK_TIMEOUT)
        .on_before_exit(move || {
            state_exit.quitting.store(true, Ordering::Release);
            state_exit.persist_config();
            state_exit.persist_session();
            state_exit.discord.clear();
            crate::platform::windows::cleanup_ephemeral_login_on_quit(&app_exit, &state_exit);
            app_exit.cleanup_before_exit();
        })
        .build()
        .map_err(|e| format_updater_error(&e.to_string()))?;

    let update = updater
        .check()
        .await
        .map_err(|e| {
            tracing::warn!("Auto-updater re-check failed before install: {e}");
            format_updater_error(&e.to_string())
        })?
        .ok_or_else(|| "Bragi is already up to date.".to_string())?;

    validate_update_download_url(&update.download_url).map_err(|e| {
        tracing::error!("Rejected updater download URL: {e}");
        e
    })?;

    let app_progress = app.clone();
    let bytes = download_update_bytes_bounded(
        updater_http_client(),
        &update.download_url,
        MAX_UPDATE_DOWNLOAD_BYTES,
        UPDATER_DOWNLOAD_TIMEOUT,
        move |downloaded, total| {
            let _ = app_progress.emit(
                "updater:progress",
                UpdateProgressEvent { downloaded, total },
            );
        },
    )
    .await
    .map_err(|e| {
        tracing::error!("Auto-updater download failed: {e}");
        format_updater_error(&e)
    })?;

    // Allow the app to exit cleanly without the tray ExitRequested handler blocking the NSIS installer.
    guard.arm_quitting();

    update.install(&bytes).map_err(|e| {
        tracing::error!("Auto-updater install failed: {e}");
        format_updater_error(&e.to_string())
    })?;

    guard.commit();
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_release_notes_trims_empty_and_truncates_long_text() {
        assert_eq!(sanitize_release_notes(None), None);
        assert_eq!(sanitize_release_notes(Some("   \n\t ")), None);
        assert_eq!(
            sanitize_release_notes(Some("  Bug fixes  ")),
            Some("Bug fixes".to_string())
        );

        let long = "a".repeat(MAX_RELEASE_NOTES_CHARS + 50);
        let sanitized = sanitize_release_notes(Some(&long)).expect("truncated notes");
        assert_eq!(sanitized.chars().count(), MAX_RELEASE_NOTES_CHARS + 1);
        assert!(sanitized.ends_with('…'));
    }

    #[test]
    fn format_updater_error_maps_common_failures_to_user_friendly_messages() {
        assert_eq!(
            format_updater_error("request failed with status 404 Not Found"),
            "No published update feed is available yet."
        );
        assert_eq!(
            format_updater_error("error sending request: dns error"),
            "Could not reach GitHub Releases. Check your internet connection and try again."
        );
        assert_eq!(
            format_updater_error("invalid minisign signature"),
            "Update signature verification failed. Installation was aborted for safety."
        );
        for sig_err in [
            "signed version mismatch",
            "missing signed version",
            "The update was signed for version 0.1.0 but the update endpoint announced version 0.2.0",
            "The update signature does not specify the version it was signed for, which `requireSignedVersion` requires",
        ] {
            assert_eq!(
                format_updater_error(sig_err),
                "Update signature verification failed. Installation was aborted for safety.",
                "expected signature error mapping for: {sig_err}"
            );
        }
        assert_eq!(
            format_updater_error("  unexpected parse error  "),
            "Update check failed: unexpected parse error"
        );
    }

    #[test]
    fn validate_update_download_url_allows_only_https_github_bragi_release_hosts() {
        let allowed = [
            "https://github.com/d0tf/bragi/releases/download/v0.1.1/Bragi_0.1.1_x64-setup.exe",
            "https://objects.githubusercontent.com/github-production-release-asset-123/asset.exe",
            "https://release-assets.githubusercontent.com/github-production-release-asset-123/asset.exe",
            "https://GITHUB.COM./d0tf/bragi/releases/download/v0.1.1/Bragi.exe",
        ];
        for raw in allowed {
            let parsed = url::Url::parse(raw).expect("valid url");
            assert!(
                validate_update_download_url(&parsed).is_ok(),
                "expected allowed update download URL: {raw}"
            );
        }

        let rejected = [
            "http://github.com/d0tf/bragi/releases/download/v0.1.1/Bragi.exe",
            "https://github.com/other/repo/releases/download/v0.1.1/evil.exe",
            "https://evil.com/Bragi.exe",
            "https://127.0.0.1/Bragi.exe",
            "https://github.com.evil.com/d0tf/bragi/releases/a.exe",
            "https://user:pass@github.com/d0tf/bragi/releases/download/v0.1.1/Bragi.exe",
            "https://github.com:8443/d0tf/bragi/releases/download/v0.1.1/Bragi.exe",
        ];
        for raw in rejected {
            let parsed = url::Url::parse(raw).expect("valid url");
            assert!(
                validate_update_download_url(&parsed).is_err(),
                "expected rejected update download URL: {raw}"
            );
        }
    }

    #[tokio::test]
    async fn download_update_bytes_bounded_enforces_size_cap_and_reports_progress() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build test client");

        // 1. Valid 128-byte payload within 256-byte cap -> returns exact bytes and progress reaches 128.
        let valid_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind valid listener");
        let valid_addr = valid_listener.local_addr().expect("valid addr");
        let valid_payload = vec![b'B'; 128];
        let valid_payload_srv = valid_payload.clone();
        let valid_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = valid_listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = socket.read(&mut req_buf).await;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    valid_payload_srv.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&valid_payload_srv).await;
            }
        });

        let valid_url = url::Url::parse(&format!("http://{valid_addr}/update.exe")).unwrap();
        let mut progress_updates: Vec<(u64, Option<u64>)> = Vec::new();
        let downloaded = download_update_bytes_bounded(
            &client,
            &valid_url,
            256,
            Duration::from_secs(5),
            |done, total| progress_updates.push((done, total)),
        )
        .await
        .expect("valid download must succeed");
        assert_eq!(downloaded, valid_payload);
        assert_eq!(progress_updates.last(), Some(&(128, Some(128))));
        let _ = valid_task.await;

        // 2. Payload with Content-Length exceeding cap -> rejected upfront.
        let cl_over_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind cl_over listener");
        let cl_over_addr = cl_over_listener.local_addr().expect("cl_over addr");
        let cl_over_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = cl_over_listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = socket.read(&mut req_buf).await;
                let header = "HTTP/1.1 200 OK\r\nContent-Length: 512\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(header.as_bytes()).await;
            }
        });

        let cl_over_url = url::Url::parse(&format!("http://{cl_over_addr}/update.exe")).unwrap();
        let mut cl_over_progress_calls = 0usize;
        let cl_over_err = download_update_bytes_bounded(
            &client,
            &cl_over_url,
            256,
            Duration::from_secs(5),
            |_, _| cl_over_progress_calls += 1,
        )
        .await
        .expect_err("oversized Content-Length must fail upfront");
        assert!(cl_over_err.contains("exceeds maximum allowed size"));
        assert_eq!(cl_over_progress_calls, 0);
        let _ = cl_over_task.await;

        // 3. Streaming payload without Content-Length exceeding cap -> rejected mid-stream.
        let stream_over_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind stream_over listener");
        let stream_over_addr = stream_over_listener.local_addr().expect("stream_over addr");
        let stream_over_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = stream_over_listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = socket.read(&mut req_buf).await;
                let header = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(header.as_bytes()).await;
                let body = vec![b'X'; 512];
                let _ = socket.write_all(&body).await;
            }
        });

        let stream_over_url =
            url::Url::parse(&format!("http://{stream_over_addr}/update.exe")).unwrap();
        let stream_over_err = download_update_bytes_bounded(
            &client,
            &stream_over_url,
            256,
            Duration::from_secs(5),
            |_, _| {},
        )
        .await
        .expect_err("oversized stream without Content-Length must fail mid-stream");
        assert!(stream_over_err.contains("exceeded maximum allowed size"));
        let _ = stream_over_task.await;

        // 4. HTTP 500 error -> rejected.
        let err500_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind 500 listener");
        let err500_addr = err500_listener.local_addr().expect("500 addr");
        let err500_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = err500_listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = socket.read(&mut req_buf).await;
                let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let err500_url = url::Url::parse(&format!("http://{err500_addr}/update.exe")).unwrap();
        let err500 = download_update_bytes_bounded(
            &client,
            &err500_url,
            256,
            Duration::from_secs(5),
            |_, _| {},
        )
        .await
        .expect_err("HTTP 500 must fail");
        assert!(err500.contains("HTTP status 500"));
        let _ = err500_task.await;
    }

    #[tokio::test]
    async fn updater_redirect_policy_blocks_off_allowlist_hosts_and_ports() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let hits = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind updater redirect test listener");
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
                let location = if req.starts_with("GET /to-evil-host ") {
                    "https://evil.example/asset.exe"
                } else if req.starts_with("GET /to-custom-port ") {
                    "https://github.com:8443/d0tf/bragi/releases/download/v0.1.1/Bragi.exe"
                } else {
                    "http://127.0.0.1/asset.exe"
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
            .redirect(build_updater_redirect_policy())
            .build()
            .expect("build client with updater redirect policy");

        for path in ["/to-evil-host", "/to-custom-port", "/to-loopback-http"] {
            let err = client
                .get(format!("http://{addr}{path}"))
                .send()
                .await
                .expect_err("expected off-allowlist redirect to be blocked");
            assert!(
                err.is_redirect(),
                "expected redirect error for {path}, got: {err:?}"
            );
        }

        assert_eq!(hits.load(Ordering::SeqCst), 3);
        server.abort();
    }

    #[test]
    fn install_guard_rejects_concurrent_acquisition_and_resets_quitting_unless_committed() {
        let in_progress = AtomicBool::new(false);
        let quitting = AtomicBool::new(false);

        // 1. Concurrent acquisition rejection & clean release on drop
        {
            let guard = InstallGuard::acquire_with(&in_progress, &quitting)
                .expect("first InstallGuard acquisition should succeed");
            assert!(in_progress.load(Ordering::Acquire));
            assert!(!quitting.load(Ordering::Acquire));

            let err = match InstallGuard::acquire_with(&in_progress, &quitting) {
                Ok(_) => panic!("concurrent InstallGuard acquisition must be rejected"),
                Err(e) => e,
            };
            assert!(err.contains("already in progress"));
            drop(guard);
        }
        assert!(!in_progress.load(Ordering::Acquire));
        assert!(!quitting.load(Ordering::Acquire));

        // 2. Armed quitting flag resets to false if dropped without commit()
        {
            let mut guard = InstallGuard::acquire_with(&in_progress, &quitting)
                .expect("re-acquire after drop should succeed");
            guard.arm_quitting();
            assert!(quitting.load(Ordering::Acquire));
        }
        assert!(!in_progress.load(Ordering::Acquire));
        assert!(
            !quitting.load(Ordering::Acquire),
            "quitting must reset to false when InstallGuard drops without commit()"
        );

        // 3. Armed quitting flag is preserved after commit(), while lock is released
        {
            let mut guard = InstallGuard::acquire_with(&in_progress, &quitting)
                .expect("re-acquire for commit test should succeed");
            guard.arm_quitting();
            assert!(quitting.load(Ordering::Acquire));
            guard.commit();
        }
        assert!(!in_progress.load(Ordering::Acquire));
        assert!(
            quitting.load(Ordering::Acquire),
            "quitting must remain true after InstallGuard::commit()"
        );
    }
}
