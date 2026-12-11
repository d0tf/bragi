mod cookies;
mod profile;
mod storage;

pub use cookies::{
    MAX_COOKIE_INPUT_BYTES, YTM_WEB_CLIENT_VERSION, YTM_WEB_ORIGIN, build_sapisidhash_header,
    build_web_remix_auth_headers, compact_ytm_cookie, extract_sapisid, parse_cookie_input,
};
pub use profile::{
    WebRemixProfileCheck, check_web_remix_profile, fetch_web_remix_profile,
    parse_account_menu_profile, parse_accounts_list_profile, parse_data_api_channel_profile,
};
pub use storage::SecureCacheStorage;

use crate::models::{AuthState, DeviceLoginPrompt};
use profile::build_authenticated_state;
use reqwest::Client;
use rustypipe::client::{OauthDeviceCode, RustyPipe};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
#[cfg(test)]
use storage::SecretStore;
use storage::{YtmCookieStore, clear_os_cache_secrets};
use tokio::sync::Mutex;

const MIN_DEVICE_POLL_INTERVAL_SECS: u64 = 5;
const MAX_DEVICE_POLL_INTERVAL_SECS: u64 = 30;
const SLOW_DOWN_BACKOFF_STEP_SECS: u64 = 5;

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

/// Official Google regional domains (`https://www.google.com/supported_domains`) used during
/// Google Sign-In / 2-Step Verification `CheckCookie` -> `SetSID` cross-domain cookie redirects
/// (e.g. `accounts.google.co.id`, `accounts.google.co.uk`, `accounts.google.com.sg`).
const GOOGLE_REGIONAL_DOMAINS: &[&str] = &[
    "google.com",
    "google.ad",
    "google.ae",
    "google.com.af",
    "google.com.ag",
    "google.al",
    "google.am",
    "google.co.ao",
    "google.com.ar",
    "google.as",
    "google.at",
    "google.com.au",
    "google.az",
    "google.ba",
    "google.com.bd",
    "google.be",
    "google.bf",
    "google.bg",
    "google.com.bh",
    "google.bi",
    "google.bj",
    "google.com.bn",
    "google.com.bo",
    "google.com.br",
    "google.bs",
    "google.bt",
    "google.co.bw",
    "google.by",
    "google.com.bz",
    "google.ca",
    "google.cd",
    "google.cf",
    "google.cg",
    "google.ch",
    "google.ci",
    "google.co.ck",
    "google.cl",
    "google.cm",
    "google.cn",
    "google.com.co",
    "google.co.cr",
    "google.com.cu",
    "google.cv",
    "google.com.cy",
    "google.cz",
    "google.de",
    "google.dj",
    "google.dk",
    "google.dm",
    "google.com.do",
    "google.dz",
    "google.com.ec",
    "google.ee",
    "google.com.eg",
    "google.es",
    "google.com.et",
    "google.fi",
    "google.com.fj",
    "google.fm",
    "google.fr",
    "google.ga",
    "google.ge",
    "google.gg",
    "google.com.gh",
    "google.com.gi",
    "google.gl",
    "google.gm",
    "google.gr",
    "google.com.gt",
    "google.gy",
    "google.com.hk",
    "google.hn",
    "google.hr",
    "google.ht",
    "google.hu",
    "google.co.id",
    "google.ie",
    "google.co.il",
    "google.im",
    "google.co.in",
    "google.iq",
    "google.is",
    "google.it",
    "google.je",
    "google.com.jm",
    "google.jo",
    "google.co.jp",
    "google.co.ke",
    "google.com.kh",
    "google.ki",
    "google.kg",
    "google.co.kr",
    "google.com.kw",
    "google.kz",
    "google.la",
    "google.com.lb",
    "google.li",
    "google.lk",
    "google.co.ls",
    "google.lt",
    "google.lu",
    "google.lv",
    "google.com.ly",
    "google.co.ma",
    "google.md",
    "google.me",
    "google.mg",
    "google.mk",
    "google.ml",
    "google.com.mm",
    "google.mn",
    "google.com.mt",
    "google.mu",
    "google.mv",
    "google.mw",
    "google.com.mx",
    "google.com.my",
    "google.co.mz",
    "google.com.na",
    "google.com.ng",
    "google.com.ni",
    "google.ne",
    "google.nl",
    "google.no",
    "google.com.np",
    "google.nr",
    "google.nu",
    "google.co.nz",
    "google.com.om",
    "google.com.pa",
    "google.com.pe",
    "google.com.pg",
    "google.com.ph",
    "google.com.pk",
    "google.pl",
    "google.pn",
    "google.com.pr",
    "google.ps",
    "google.pt",
    "google.com.py",
    "google.com.qa",
    "google.ro",
    "google.ru",
    "google.rw",
    "google.com.sa",
    "google.com.sb",
    "google.sc",
    "google.se",
    "google.com.sg",
    "google.sh",
    "google.si",
    "google.sk",
    "google.com.sl",
    "google.sn",
    "google.so",
    "google.sm",
    "google.sr",
    "google.st",
    "google.com.sv",
    "google.td",
    "google.tg",
    "google.co.th",
    "google.com.tj",
    "google.tl",
    "google.tm",
    "google.tn",
    "google.to",
    "google.com.tr",
    "google.tt",
    "google.com.tw",
    "google.co.tz",
    "google.com.ua",
    "google.co.ug",
    "google.co.uk",
    "google.com.uy",
    "google.co.uz",
    "google.com.vc",
    "google.co.ve",
    "google.co.vi",
    "google.com.vn",
    "google.vu",
    "google.ws",
    "google.rs",
    "google.co.za",
    "google.co.zm",
    "google.co.zw",
    "google.cat",
];

fn matches_domain_or_subdomain(host: &str, domain: &str) -> bool {
    if host == domain {
        return true;
    }
    host.strip_suffix(domain)
        .and_then(|prefix| prefix.strip_suffix('.'))
        .is_some_and(|sub| {
            !sub.is_empty() && !sub.starts_with('.') && !sub.ends_with('.') && !sub.contains("..")
        })
}

/// Allowlist for navigations inside the ephemeral YouTube Music sign-in WebView2 popup.
/// Permits `about:blank` and HTTPS navigations to Google / YouTube auth origins (including
/// subdomains and official regional Google ccTLDs needed for 2-Step Verification `SetSID`
/// redirects such as `accounts.google.co.id`) while rejecting insecure schemes, embedded
/// credentials, and unrelated third-party hosts.
pub fn is_allowed_login_navigation_url(url: &url::Url) -> bool {
    if url.as_str().eq_ignore_ascii_case("about:blank") {
        return true;
    }
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(raw_host) = url.host_str() else {
        return false;
    };
    let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.starts_with('.') || host.contains("..") {
        return false;
    }
    matches_domain_or_subdomain(&host, "youtube.com")
        || GOOGLE_REGIONAL_DOMAINS
            .iter()
            .any(|domain| matches_domain_or_subdomain(&host, domain))
}

/// Validates that an OAuth device verification URL is an HTTPS Google URL with no embedded
/// userinfo credentials before opening it in the OS browser or appending `user_code`.
pub fn is_valid_device_verification_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(raw_host) = parsed.host_str() else {
        return false;
    };
    let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.starts_with('.') {
        return false;
    }
    host == "google.com" || host.ends_with(".google.com")
}

/// Validates a Google device verification URL and safely appends `user_code` as a URL-encoded
/// query parameter.
pub fn build_device_verification_url(
    verification_url: &str,
    user_code: &str,
) -> Result<String, String> {
    if !is_valid_device_verification_url(verification_url) {
        return Err("Refusing to use unexpected verification URL".into());
    }
    let mut parsed = url::Url::parse(verification_url.trim())
        .map_err(|_| "Invalid verification URL".to_string())?;
    parsed.query_pairs_mut().append_pair("user_code", user_code);
    Ok(parsed.to_string())
}

/// Remove an ephemeral WebView2 profile directory with bounded retries so child processes
/// (`msedgewebview2.exe`) have time to release SQLite file locks after window destruction.
pub async fn purge_dir_with_retry(path: &std::path::Path) {
    purge_dir_with_retry_if(path, || true).await;
}

async fn purge_dir_with_retry_if(path: &std::path::Path, should_continue: impl Fn() -> bool) {
    if !path.exists() {
        return;
    }
    const MAX_ATTEMPTS: usize = 8;
    let mut last_err = None;
    for attempt in 0..MAX_ATTEMPTS {
        if !should_continue() {
            return;
        }
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                last_err = Some(e);
                if attempt + 1 < MAX_ATTEMPTS {
                    if !should_continue() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        }
    }
    if should_continue() && path.exists() {
        tracing::warn!(
            "Failed to purge ephemeral WebView profile directory {} after {MAX_ATTEMPTS} attempts: {:?}",
            path.display(),
            last_err
        );
    }
}

/// Best-effort synchronous cleanup of an ephemeral WebView2 profile directory for
/// immediate app-exit paths (`tray_quit` / window close) where async tasks will not run.
pub fn purge_dir_best_effort_sync(path: &std::path::Path) {
    if !path.exists() {
        return;
    }
    if let Err(err) = std::fs::remove_dir_all(path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            tracing::debug!(
                "Deferred ephemeral WebView profile cleanup for {} until next startup: {err}",
                path.display()
            );
        }
    }
}

#[cfg(not(test))]
struct CookieStoreBackend(YtmCookieStore);

#[cfg(not(test))]
impl CookieStoreBackend {
    fn os() -> Self {
        Self(YtmCookieStore::new())
    }

    fn load(&self) -> Option<String> {
        self.0.load()
    }

    fn save(&self, cookie: &str) -> Result<(), String> {
        self.0.save(cookie)
    }

    fn clear(&self) {
        self.0.clear();
    }
}

#[cfg(test)]
enum CookieStoreBackend {
    Os(YtmCookieStore),
    Mock(Box<dyn SecretStore>),
}

#[cfg(test)]
impl CookieStoreBackend {
    fn os() -> Self {
        Self::Os(YtmCookieStore::new())
    }

    fn mock(secrets: Box<dyn SecretStore>) -> Self {
        Self::Mock(secrets)
    }

    fn load(&self) -> Option<String> {
        match self {
            Self::Os(s) => s.load(),
            Self::Mock(s) => s.get(),
        }
    }

    fn save(&self, cookie: &str) -> Result<(), String> {
        match self {
            Self::Os(s) => s.save(cookie),
            Self::Mock(s) => s.set(cookie),
        }
    }

    fn clear(&self) {
        match self {
            Self::Os(s) => s.clear(),
            Self::Mock(s) => s.delete(),
        }
    }
}

pub struct AuthManager {
    pending_code: Arc<Mutex<Option<PendingDeviceLogin>>>,
    state: Arc<Mutex<AuthState>>,
    ytm_cookie: Arc<Mutex<Option<String>>>,
    cookie_store: CookieStoreBackend,
    fallback_file: PathBuf,
    webview_profile_dir: PathBuf,
    login_generation: Arc<AtomicU64>,
}

fn offline_signed_in_state() -> AuthState {
    AuthState {
        is_logged_in: true,
        account_name: Some("YouTube Music".into()),
        account_handle: Some("Offline — will sync when connected".into()),
        avatar_url: None,
    }
}

fn decide_startup_cookie_outcome(
    verdict: WebRemixProfileCheck,
    clear_stored_cookie: impl FnOnce(),
) -> Option<AuthState> {
    match verdict {
        WebRemixProfileCheck::Authenticated(profile) => Some(profile),
        WebRemixProfileCheck::TransientError => {
            tracing::warn!(
                "Could not verify YouTube Music session (network unavailable); keeping saved session"
            );
            Some(offline_signed_in_state())
        }
        WebRemixProfileCheck::Unauthorized => {
            tracing::warn!("Cached YouTube Music web cookie expired or invalid; clearing");
            clear_stored_cookie();
            None
        }
    }
}

impl AuthManager {
    pub fn new(fallback_file: PathBuf, webview_profile_dir: PathBuf) -> Self {
        Self {
            pending_code: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(AuthState::default())),
            ytm_cookie: Arc::new(Mutex::new(None)),
            cookie_store: CookieStoreBackend::os(),
            fallback_file,
            webview_profile_dir,
            login_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(test)]
    fn with_secret_store(
        fallback_file: PathBuf,
        webview_profile_dir: PathBuf,
        cookie_secrets: Box<dyn SecretStore>,
    ) -> Self {
        Self {
            pending_code: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(AuthState::default())),
            ytm_cookie: Arc::new(Mutex::new(None)),
            cookie_store: CookieStoreBackend::mock(cookie_secrets),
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

    pub fn current_login_generation(&self) -> u64 {
        self.login_generation.load(Ordering::SeqCst)
    }

    pub fn is_login_generation_current(&self, generation: u64) -> bool {
        self.login_generation.load(Ordering::SeqCst) == generation
    }

    pub async fn purge_webview_profile_dir(&self, expected_generation: Option<u64>) {
        purge_dir_with_retry_if(&self.webview_profile_dir, || {
            expected_generation.is_none_or(|g| self.is_login_generation_current(g))
        })
        .await;
    }

    pub fn purge_webview_profile_dir_sync(&self) {
        purge_dir_best_effort_sync(&self.webview_profile_dir);
    }

    /// Check if an existing YouTube Music web session cookie (or legacy OAuth token) is valid on startup.
    /// Returns `None` if `login_generation` was superseded while checking, skipping all state/cookie writes.
    pub async fn check_existing_session(&self, http: &Client, rp: &RustyPipe) -> Option<AuthState> {
        self.check_existing_session_with(http, rp, |cookie| async move {
            check_web_remix_profile(http, &cookie).await
        })
        .await
    }

    async fn check_existing_session_with<F, Fut>(
        &self,
        http: &Client,
        rp: &RustyPipe,
        check_profile: F,
    ) -> Option<AuthState>
    where
        F: FnOnce(String) -> Fut,
        Fut: std::future::Future<Output = WebRemixProfileCheck>,
    {
        let generation = self.current_login_generation();
        if self.webview_profile_dir.exists() {
            self.purge_webview_profile_dir(Some(generation)).await;
        }
        if !self.is_login_generation_current(generation) {
            return None;
        }

        if let Some(cookie) = self.cookie_store.load() {
            let verdict = check_profile(cookie.clone()).await;
            if !self.is_login_generation_current(generation) {
                return None;
            }
            let mut ytm_guard = self.ytm_cookie.lock().await;
            if !self.is_login_generation_current(generation) {
                return None;
            }
            let mut should_clear_rp = false;
            if let Some(profile) = decide_startup_cookie_outcome(verdict, || {
                self.cookie_store.clear();
                should_clear_rp = true;
            }) {
                let _ = rp.user_auth_set_cookie(&cookie).await;
                if !self.is_login_generation_current(generation) {
                    return None;
                }
                let mut state_guard = self.state.lock().await;
                if !self.is_login_generation_current(generation) {
                    return None;
                }
                *ytm_guard = Some(cookie);
                *state_guard = profile.clone();
                return Some(profile);
            }
            if should_clear_rp {
                let _ = rp.user_auth_remove_cookie().await;
                if !self.is_login_generation_current(generation) {
                    return None;
                }
            }
        }

        // Legacy fallback: check existing RustyPipe OAuth token
        let logged_in = rp.user_auth_check_login().await.is_ok();
        if !self.is_login_generation_current(generation) {
            return None;
        }
        let next = if logged_in {
            build_authenticated_state(http, rp).await
        } else {
            AuthState::default()
        };
        if !self.is_login_generation_current(generation) {
            return None;
        }
        let mut state_guard = self.state.lock().await;
        if !self.is_login_generation_current(generation) {
            return None;
        }
        *state_guard = next.clone();
        Some(next)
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
        self.complete_cookie_login_with(
            rp,
            raw_input,
            expected_generation,
            |cookie| async move { fetch_web_remix_profile(http, &cookie).await },
            |cookie| async move { rp.user_auth_set_cookie(&cookie).await },
        )
        .await
    }

    async fn complete_cookie_login_with<F, Fut, S, SFut>(
        &self,
        rp: &RustyPipe,
        raw_input: &str,
        expected_generation: Option<u64>,
        fetch_profile: F,
        sync_rp_cookie: S,
    ) -> Result<AuthState, String>
    where
        F: FnOnce(String) -> Fut,
        Fut: std::future::Future<Output = Option<AuthState>>,
        S: FnOnce(String) -> SFut,
        SFut: std::future::Future<Output = Result<(), rustypipe::error::Error>>,
    {
        let cookie = parse_cookie_input(raw_input)?;
        let profile = fetch_profile(cookie.clone()).await.ok_or_else(|| {
            "Could not verify YouTube Music session. Make sure you are signed in on music.youtube.com and try again."
                .to_string()
        })?;

        if let Some(generation) = expected_generation {
            if !self.is_login_generation_current(generation) {
                return Err("Sign-in was cancelled".into());
            }
        }

        // Serialize cookie_store persistence, RustyPipe cookie sync, and rollback cleanup under
        // `ytm_cookie` (preserving `ytm_cookie -> state` lock order) so a superseded login
        // cleans up before a newer concurrent login acquires the lock and saves its cookie.
        let mut ytm_guard = self.ytm_cookie.lock().await;
        if let Some(generation) = expected_generation {
            if !self.is_login_generation_current(generation) {
                return Err("Sign-in was cancelled".into());
            }
        }

        self.cookie_store.save(&cookie).map_err(|e| {
            format!("Failed to store session securely in Windows Credential Manager: {e}")
        })?;

        // Best-effort sync to RustyPipe cookie store so music_* helpers also work when available
        if let Err(e) = sync_rp_cookie(cookie.clone()).await {
            tracing::warn!("RustyPipe cookie sync skipped (direct WEB_REMIX remains active): {e}");
        }

        if let Some(generation) = expected_generation {
            if !self.is_login_generation_current(generation) {
                self.cookie_store.clear();
                let _ = rp.user_auth_remove_cookie().await;
                return Err("Sign-in was cancelled".into());
            }
        }

        let mut state_guard = self.state.lock().await;
        if let Some(generation) = expected_generation {
            if !self.is_login_generation_current(generation) {
                drop(state_guard);
                self.cookie_store.clear();
                let _ = rp.user_auth_remove_cookie().await;
                return Err("Sign-in was cancelled".into());
            }
        }
        *ytm_guard = Some(cookie);
        *state_guard = profile.clone();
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

        let prefilled_url = build_device_verification_url(&code.verification_url, &code.user_code)?;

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

    pub async fn cancel_pending_login(&self) -> u64 {
        let mut pending = self.pending_code.lock().await;
        let generation = self.login_generation.fetch_add(1, Ordering::SeqCst) + 1;
        *pending = None;
        generation
    }

    pub async fn logout(&self, rp: &RustyPipe) -> AuthState {
        let generation = {
            let mut pending = self.pending_code.lock().await;
            let generation = self.login_generation.fetch_add(1, Ordering::SeqCst) + 1;
            *pending = None;
            generation
        };
        *self.ytm_cookie.lock().await = None;
        self.cookie_store.clear();
        let _ = rp.user_auth_remove_cookie().await;
        let _ = rp.user_auth_logout().await;
        clear_os_cache_secrets();
        let _ = std::fs::remove_file(&self.fallback_file);
        self.purge_webview_profile_dir(Some(generation)).await;
        let cleared = AuthState::default();
        *self.state.lock().await = cleared.clone();
        cleared
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use storage::tests::{MockSecretStore, TempCacheFile};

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
    fn allows_only_google_and_youtube_https_login_urls() {
        let allowed = [
            "about:blank",
            "https://accounts.google.com/ServiceLogin?service=youtube",
            "https://accounts.google.co.id/accounts/SetSID?ssdc=1",
            "https://accounts.google.co.uk/accounts/SetSID",
            "https://accounts.google.com.sg/accounts/SetSID",
            "https://accounts.google.co.jp/accounts/SetSID",
            "https://accounts.google.de/accounts/SetSID",
            "https://google.co.id/",
            "https://google.com/",
            "https://accounts.youtube.com/accounts/SetSID",
            "https://music.youtube.com/",
            "https://www.youtube.com/signin",
            "https://youtube.com/",
            "https://myaccount.google.com/security",
            "https://gds.google.com/web/chip",
            "https://ACCOUNTS.GOOGLE.COM/v3/signin",
            "https://ACCOUNTS.GOOGLE.CO.ID/accounts/SetSID",
        ];
        for raw in allowed {
            let parsed = url::Url::parse(raw).expect("valid allowed url");
            assert!(
                is_allowed_login_navigation_url(&parsed),
                "expected allowed URL: {raw}"
            );
        }

        // Top-level on_navigation allowlist rejects gstatic/googleusercontent (subresource
        // images/scripts from those hosts still load without being permitted for top-level navigation).
        let rejected = [
            "http://accounts.google.com/",
            "http://accounts.google.co.id/",
            "http://music.youtube.com/",
            "https://user:pass@accounts.google.co.id/",
            "https://ssl.gstatic.com/accounts/ui/logo.png",
            "https://lh3.googleusercontent.com/a/default",
            "https://evil.example.com/accounts.google.com",
            "https://evilgoogle.com/",
            "https://evilgoogle.co.id/",
            "https://accounts.google.co.id.evil.com/",
            "https://.google.com/",
            "https://.google.co.id/",
            "https://a..google.co.id/",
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

    #[test]
    fn validates_and_encodes_device_verification_urls() {
        assert_eq!(
            build_device_verification_url("https://www.google.com/device", "ABCD-1234")
                .expect("valid google device url"),
            "https://www.google.com/device?user_code=ABCD-1234"
        );
        assert_eq!(
            build_device_verification_url("https://www.google.com/device?hl=en", "AB&CD=1 2/3")
                .expect("encodes special chars in user_code"),
            "https://www.google.com/device?hl=en&user_code=AB%26CD%3D1+2%2F3"
        );
        assert!(is_valid_device_verification_url(
            "https://google.com/device"
        ));
        assert!(is_valid_device_verification_url(
            "https://WWW.GOOGLE.COM/device"
        ));

        for invalid in [
            "http://www.google.com/device",
            "https://evilgoogle.com/device",
            "https://.google.com/device",
            "https://user:pass@www.google.com/device",
            "https://user@www.google.com/device",
            "https://music.youtube.com/device",
            "javascript:alert(1)",
            "not a url",
        ] {
            assert!(
                !is_valid_device_verification_url(invalid),
                "expected invalid verification URL: {invalid}"
            );
            assert!(
                build_device_verification_url(invalid, "ABCD-1234").is_err(),
                "expected build_device_verification_url to reject: {invalid}"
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
        assert!(
            !dir.exists(),
            "ephemeral webview profile dir should be purged"
        );
    }

    #[test]
    fn purge_dir_best_effort_sync_removes_temp_profile_and_handles_missing_dir() {
        struct CleanupGuard(PathBuf);
        impl Drop for CleanupGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let unique = format!(
            "bragi-test-webview-sync-purge-{}-{seq}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let _guard = CleanupGuard(dir.clone());

        let nested = dir.join("EBWebView").join("Default").join("Network");
        std::fs::create_dir_all(&nested).expect("create temp webview profile tree");
        std::fs::write(nested.join("Cookies"), b"dummy-sqlite-cookies")
            .expect("write dummy cookie file");
        std::fs::write(dir.join("Local State"), b"{}").expect("write dummy state file");
        assert!(dir.exists());

        purge_dir_best_effort_sync(&dir);
        assert!(
            !dir.exists(),
            "ephemeral webview profile dir should be removed synchronously"
        );

        // Calling a second time on a now-missing directory must return cleanly without panicking.
        purge_dir_best_effort_sync(&dir);
        assert!(!dir.exists());
    }

    #[test]
    fn startup_cookie_decision_preserves_session_on_transient_error_and_clears_on_unauthorized() {
        let mut cleared = false;
        let transient = decide_startup_cookie_outcome(WebRemixProfileCheck::TransientError, || {
            cleared = true;
        })
        .expect("transient error must keep offline signed-in state");
        assert!(transient.is_logged_in);
        assert!(!cleared, "saved cookie must NOT be cleared when offline");

        let mut unauth_cleared = false;
        let unauth = decide_startup_cookie_outcome(WebRemixProfileCheck::Unauthorized, || {
            unauth_cleared = true;
        });
        assert!(unauth.is_none());
        assert!(
            unauth_cleared,
            "expired/unauthorized cookie must be cleared"
        );

        let authed_profile = AuthState {
            is_logged_in: true,
            account_name: Some("Tester".into()),
            account_handle: Some("@tester".into()),
            avatar_url: None,
        };
        let mut ok_cleared = false;
        let ok = decide_startup_cookie_outcome(
            WebRemixProfileCheck::Authenticated(authed_profile),
            || ok_cleared = true,
        )
        .expect("authenticated profile should return Some");
        assert!(ok.is_logged_in);
        assert_eq!(ok.account_name.as_deref(), Some("Tester"));
        assert_eq!(ok.account_handle.as_deref(), Some("@tester"));
        assert!(!ok_cleared);
    }

    #[tokio::test]
    async fn superseded_login_generation_aborts_cookie_login_and_session_check_without_mutating_state()
     {
        let temp = TempCacheFile::unique("login-gen-race");
        let (rp_store, _rp_slot) = MockSecretStore::new();
        let (cookie_store, cookie_slot) = MockSecretStore::new();
        let webview_dir = std::env::temp_dir().join(format!(
            "bragi-test-webview-gen-race-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&webview_dir);

        let mgr = Arc::new(AuthManager::with_secret_store(
            temp.path(),
            webview_dir.clone(),
            Box::new(cookie_store),
        ));
        let http = Client::new();
        let rp = RustyPipe::builder()
            .storage(Box::new(SecureCacheStorage::with_secret_store(
                temp.path(),
                Box::new(rp_store),
            )))
            .no_reporter()
            .build()
            .expect("failed to construct test RustyPipe client");

        // 1) complete_cookie_login superseded during profile fetch aborts before saving cookie/state.
        let gen1 = mgr.next_login_generation();
        let mgr_1 = Arc::clone(&mgr);
        let rp_1 = rp.clone();
        let res1 = mgr
            .complete_cookie_login_with(
                &rp,
                "SAPISID=test_sapisid; SID=test_sid",
                Some(gen1),
                |_cookie| async move {
                    mgr_1.next_login_generation();
                    Some(AuthState {
                        is_logged_in: true,
                        account_name: Some("Stale".into()),
                        account_handle: None,
                        avatar_url: None,
                    })
                },
                |c| async move { rp_1.user_auth_set_cookie(&c).await },
            )
            .await;
        assert!(res1.is_err());
        assert!(cookie_slot.lock().unwrap().is_none());
        assert!(mgr.get_ytm_cookie().await.is_none());
        assert!(!mgr.get_state().await.is_logged_in);

        // 2) complete_cookie_login superseded during rp.user_auth_set_cookie clears saved cookie & aborts.
        let gen2 = mgr.next_login_generation();
        let mgr_2 = Arc::clone(&mgr);
        let rp_2 = rp.clone();
        let res2 = mgr
            .complete_cookie_login_with(
                &rp,
                "SAPISID=test_sapisid; SID=test_sid",
                Some(gen2),
                |_cookie| async {
                    Some(AuthState {
                        is_logged_in: true,
                        account_name: Some("Race".into()),
                        account_handle: None,
                        avatar_url: None,
                    })
                },
                |c| async move {
                    let out = rp_2.user_auth_set_cookie(&c).await;
                    mgr_2.cancel_pending_login().await;
                    out
                },
            )
            .await;
        assert!(res2.is_err());
        assert!(
            cookie_slot.lock().unwrap().is_none(),
            "superseded login must clear cookie store after rp sync"
        );
        assert!(mgr.get_ytm_cookie().await.is_none());
        assert!(!mgr.get_state().await.is_logged_in);

        // 3) check_existing_session superseded during check_profile returns None without mutating state or clearing cookie.
        *cookie_slot.lock().unwrap() = Some("SAPISID=saved; SID=saved".to_string());
        let mgr_3 = Arc::clone(&mgr);
        let session_res = mgr
            .check_existing_session_with(&http, &rp, |_cookie| async move {
                mgr_3.next_login_generation();
                WebRemixProfileCheck::Unauthorized
            })
            .await;
        assert!(
            session_res.is_none(),
            "superseded check_existing_session must return None"
        );
        assert_eq!(
            cookie_slot.lock().unwrap().as_deref(),
            Some("SAPISID=saved; SID=saved"),
            "superseded check_existing_session must not clear stored cookie"
        );
        assert!(mgr.get_ytm_cookie().await.is_none());
        assert!(!mgr.get_state().await.is_logged_in);

        // 4) purge_webview_profile_dir aborts immediately if expected_generation is superseded.
        std::fs::create_dir_all(&webview_dir).expect("create temp webview dir");
        let stale_purge_gen = mgr.current_login_generation();
        let _ = mgr.next_login_generation();
        mgr.purge_webview_profile_dir(Some(stale_purge_gen)).await;
        assert!(
            webview_dir.exists(),
            "stale purge must not delete a newly opened login profile dir"
        );
        let _ = std::fs::remove_dir_all(&webview_dir);
    }

    #[tokio::test]
    async fn superseded_cookie_login_does_not_wipe_newer_concurrent_login_cookie() {
        let temp = TempCacheFile::unique("concurrent-cookie-login");
        let (rp_store, _rp_slot) = MockSecretStore::new();
        let (cookie_store, cookie_slot) = MockSecretStore::new();
        let webview_dir = std::env::temp_dir().join(format!(
            "bragi-test-webview-concurrent-login-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&webview_dir);

        let mgr = Arc::new(AuthManager::with_secret_store(
            temp.path(),
            webview_dir.clone(),
            Box::new(cookie_store),
        ));
        let rp = RustyPipe::builder()
            .storage(Box::new(SecureCacheStorage::with_secret_store(
                temp.path(),
                Box::new(rp_store),
            )))
            .no_reporter()
            .build()
            .expect("failed to construct test RustyPipe client");

        let (entered_sync_tx, entered_sync_rx) = tokio::sync::oneshot::channel::<()>();
        let (resume_sync_tx, resume_sync_rx) = tokio::sync::oneshot::channel::<()>();
        let (fetch2_done_tx, fetch2_done_rx) = tokio::sync::oneshot::channel::<()>();

        let gen1 = mgr.next_login_generation();
        let mgr_1 = Arc::clone(&mgr);
        let rp_1 = rp.clone();
        let rp_1_arg = rp.clone();
        let task1 = tokio::spawn(async move {
            mgr_1
                .complete_cookie_login_with(
                    &rp_1_arg,
                    "SAPISID=cookie_1; SID=sid_1",
                    Some(gen1),
                    |_cookie| async move {
                        Some(AuthState {
                            is_logged_in: true,
                            account_name: Some("User 1".into()),
                            account_handle: None,
                            avatar_url: None,
                        })
                    },
                    |c| async move {
                        let out = rp_1.user_auth_set_cookie(&c).await;
                        let _ = entered_sync_tx.send(());
                        let _ = resume_sync_rx.await;
                        out
                    },
                )
                .await
        });

        entered_sync_rx
            .await
            .expect("task1 should enter sync_rp_cookie");
        assert_eq!(
            cookie_slot.lock().unwrap().as_deref(),
            Some("SAPISID=cookie_1; SID=sid_1")
        );

        let gen2 = mgr.next_login_generation();
        let mgr_2 = Arc::clone(&mgr);
        let rp_2 = rp.clone();
        let rp_2_arg = rp.clone();
        let task2 = tokio::spawn(async move {
            mgr_2
                .complete_cookie_login_with(
                    &rp_2_arg,
                    "SAPISID=cookie_2; SID=sid_2",
                    Some(gen2),
                    |_cookie| async move {
                        let _ = fetch2_done_tx.send(());
                        Some(AuthState {
                            is_logged_in: true,
                            account_name: Some("User 2".into()),
                            account_handle: None,
                            avatar_url: None,
                        })
                    },
                    |c| async move { rp_2.user_auth_set_cookie(&c).await },
                )
                .await
        });

        fetch2_done_rx
            .await
            .expect("task2 should finish fetch_profile and queue on ytm_cookie lock");
        tokio::task::yield_now().await;

        let _ = resume_sync_tx.send(());

        let res1 = task1.await.expect("task1 join");
        let res2 = task2.await.expect("task2 join");
        assert!(res1.is_err(), "superseded gen=1 login must return Err");
        let auth2 = res2.expect("gen=2 login must succeed");
        assert_eq!(auth2.account_name.as_deref(), Some("User 2"));
        assert_eq!(
            cookie_slot.lock().unwrap().as_deref(),
            Some("SAPISID=cookie_2; SID=sid_2"),
            "superseded gen=1 cleanup must never wipe gen=2's persisted cookie"
        );
        assert_eq!(
            mgr.get_ytm_cookie().await.as_deref(),
            Some("SAPISID=cookie_2; SID=sid_2")
        );
        assert_eq!(
            mgr.get_state().await.account_name.as_deref(),
            Some("User 2")
        );

        let _ = std::fs::remove_dir_all(&webview_dir);
    }
}
