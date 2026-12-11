use crate::config::{DiscordConfig, DiscordStatusDisplay};
use crate::models::TrackItem;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BRAGI_DISCORD_CLIENT_ID: Option<&str> = option_env!("BRAGI_DISCORD_CLIENT_ID");

fn resolve_discord_client_id(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}
const TRACK_UPDATE_DEBOUNCE: Duration = Duration::from_millis(600);
const MIN_SEND_SPACING: Duration = Duration::from_secs(3);
const RECONNECT_BACKOFF: Duration = Duration::from_secs(5);
const HANGUL_FILLER: &str = "\u{3164}";

fn can_attempt_connect(last_attempt: Option<Instant>, now: Instant, backoff: Duration) -> bool {
    match last_attempt {
        None => true,
        Some(prev) => now.saturating_duration_since(prev) >= backoff,
    }
}

/// Compute when a coalesced track/state update should be flushed to Discord IPC.
/// Always applies a trailing debounce (`TRACK_UPDATE_DEBOUNCE`) to absorb rapid track skips,
/// and enforces `MIN_SEND_SPACING` after the last IPC write so Discord's presence rate-limit
/// bucket never drops updates and gets stuck on an earlier track.
fn compute_presence_send_deadline(
    now: Instant,
    last_sent: Option<Instant>,
    debounce: Duration,
    min_spacing: Duration,
) -> Instant {
    let debounced = now + debounce;
    match last_sent {
        None => debounced,
        Some(prev) => debounced.max(prev + min_spacing),
    }
}

fn effective_position_secs(
    base_pos: f64,
    duration_secs: f64,
    is_playing: bool,
    recorded_at: Instant,
    now: Instant,
) -> f64 {
    if !is_playing {
        return base_pos.max(0.0);
    }
    let elapsed = now.saturating_duration_since(recorded_at).as_secs_f64();
    let advanced = (base_pos + elapsed).max(0.0);
    if duration_secs > 1.0 {
        advanced.min(duration_secs)
    } else {
        advanced
    }
}

#[derive(Debug, Clone)]
pub enum DiscordCommand {
    UpdateConfig(DiscordConfig),
    UpdateTrack {
        track: TrackItem,
        is_playing: bool,
        position_secs: f64,
        duration_secs: f64,
    },
    Clear,
    Shutdown,
}

#[derive(Clone)]
pub struct DiscordHandle {
    tx: Arc<Mutex<mpsc::Sender<DiscordCommand>>>,
}

impl DiscordHandle {
    pub fn spawn(initial_cfg: DiscordConfig) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("bragi-discord-rpc".into())
            .spawn(move || {
                run_discord_worker(initial_cfg, rx);
            })
            .expect("failed to spawn discord rpc thread");
        Self {
            tx: Arc::new(Mutex::new(tx)),
        }
    }

    pub fn update_config(&self, cfg: DiscordConfig) {
        let _ = self.tx.lock().send(DiscordCommand::UpdateConfig(cfg));
    }

    pub fn update_track(
        &self,
        track: TrackItem,
        is_playing: bool,
        position_secs: f64,
        duration_secs: f64,
    ) {
        let _ = self.tx.lock().send(DiscordCommand::UpdateTrack {
            track,
            is_playing,
            position_secs,
            duration_secs,
        });
    }

    pub fn clear(&self) {
        let _ = self.tx.lock().send(DiscordCommand::Clear);
    }
}

struct LastPresenceSnapshot {
    track: TrackItem,
    is_playing: bool,
    position_secs: f64,
    duration_secs: f64,
    recorded_at: Instant,
}

fn compute_worker_wait(
    enabled: bool,
    connected: bool,
    auto_reconnect: bool,
    pending_send_at: Option<Instant>,
    last_connect_attempt: Option<Instant>,
    now: Instant,
    reconnect_backoff: Duration,
) -> Duration {
    if !enabled {
        return reconnect_backoff;
    }
    if connected {
        return pending_send_at
            .map(|deadline| reconnect_backoff.min(deadline.saturating_duration_since(now)))
            .unwrap_or(reconnect_backoff);
    }
    if pending_send_at.is_some() || auto_reconnect {
        return last_connect_attempt
            .map(|last| reconnect_backoff.saturating_sub(now.saturating_duration_since(last)))
            .unwrap_or(reconnect_backoff);
    }
    reconnect_backoff
}

fn run_discord_worker(mut cfg: DiscordConfig, rx: mpsc::Receiver<DiscordCommand>) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut connected = false;
    let mut last_track: Option<LastPresenceSnapshot> = None;
    let mut last_sent: Option<Instant> = None;
    let mut pending_send_at: Option<Instant> = None;
    let mut last_connect_attempt: Option<Instant> = None;
    let mut paused_since: Option<Instant> = None;

    loop {
        let now = Instant::now();
        let wait = compute_worker_wait(
            cfg.enabled,
            connected,
            cfg.auto_reconnect,
            pending_send_at,
            last_connect_attempt,
            now,
            RECONNECT_BACKOFF,
        );

        let first_cmd = match rx.recv_timeout(wait) {
            Ok(cmd) => Some(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                disconnect(&mut client, &mut connected);
                break;
            }
        };

        // Drain any already-queued commands immediately so rapid skip bursts coalesce cleanly.
        let mut shutdown = false;
        let mut force_immediate_flush = false;
        let mut cmd_opt = first_cmd;
        while let Some(cmd) = cmd_opt {
            let cmd_now = Instant::now();
            match cmd {
                DiscordCommand::Shutdown => {
                    shutdown = true;
                    break;
                }
                DiscordCommand::UpdateConfig(new_cfg) => {
                    let was_enabled = cfg.enabled;
                    cfg = new_cfg;
                    if !cfg.enabled {
                        pending_send_at = None;
                        disconnect(&mut client, &mut connected);
                    } else {
                        if !connected
                            && (!was_enabled
                                || can_attempt_connect(
                                    last_connect_attempt,
                                    cmd_now,
                                    RECONNECT_BACKOFF,
                                ))
                        {
                            last_connect_attempt = Some(cmd_now);
                            try_connect(&mut client, &mut connected);
                        }
                        if last_track.is_some() {
                            force_immediate_flush = true;
                        }
                    }
                }
                DiscordCommand::Clear => {
                    last_track = None;
                    paused_since = None;
                    pending_send_at = None;
                    force_immediate_flush = false;
                    if connected {
                        if let Some(c) = client.as_mut() {
                            let _ = c.clear_activity();
                        }
                    }
                }
                DiscordCommand::UpdateTrack {
                    track,
                    is_playing,
                    position_secs,
                    duration_secs,
                } => {
                    let changed = match &last_track {
                        None => true,
                        Some(prev) => {
                            let prev_live_pos = effective_position_secs(
                                prev.position_secs,
                                prev.duration_secs,
                                prev.is_playing,
                                prev.recorded_at,
                                cmd_now,
                            );
                            prev.track.video_id != track.video_id
                                || prev.is_playing != is_playing
                                || (position_secs - prev_live_pos).abs() > 2.5
                        }
                    };

                    if !is_playing {
                        if paused_since.is_none() {
                            paused_since = Some(cmd_now);
                        }
                    } else {
                        paused_since = None;
                    }

                    last_track = Some(LastPresenceSnapshot {
                        track,
                        is_playing,
                        position_secs,
                        duration_secs,
                        recorded_at: cmd_now,
                    });

                    if cfg.enabled && (changed || pending_send_at.is_some()) {
                        pending_send_at = Some(compute_presence_send_deadline(
                            cmd_now,
                            last_sent,
                            TRACK_UPDATE_DEBOUNCE,
                            MIN_SEND_SPACING,
                        ));
                    }
                }
            }
            cmd_opt = rx.try_recv().ok();
        }

        if shutdown {
            disconnect(&mut client, &mut connected);
            break;
        }

        if !cfg.enabled {
            continue;
        }

        let flush_now = Instant::now();
        if !connected && (force_immediate_flush || pending_send_at.is_some() || cfg.auto_reconnect)
        {
            if can_attempt_connect(last_connect_attempt, flush_now, RECONNECT_BACKOFF) {
                last_connect_attempt = Some(flush_now);
                try_connect(&mut client, &mut connected);
                if connected && last_track.is_some() && pending_send_at.is_none() {
                    force_immediate_flush = true;
                }
            }
        }

        let due =
            force_immediate_flush || pending_send_at.is_some_and(|deadline| flush_now >= deadline);
        if connected && due {
            if let Some(ref snap) = last_track {
                let pos = effective_position_secs(
                    snap.position_secs,
                    snap.duration_secs,
                    snap.is_playing,
                    snap.recorded_at,
                    flush_now,
                );
                if !send_presence(
                    &mut client,
                    &cfg,
                    &snap.track,
                    snap.is_playing,
                    pos,
                    snap.duration_secs,
                ) {
                    disconnect(&mut client, &mut connected);
                    // Keep pending_send_at set so the latest track flushes upon reconnect
                    pending_send_at = Some(flush_now + RECONNECT_BACKOFF);
                } else {
                    last_sent = Some(flush_now);
                    pending_send_at = None;
                }
            } else {
                pending_send_at = None;
            }
        }

        // Auto-clear presence after pause inactivity timeout
        if connected && cfg.activity_timeout_enabled && cfg.clear_on_pause_timeout_secs > 0 {
            if let Some(since) = paused_since {
                if since.elapsed() >= Duration::from_secs(cfg.clear_on_pause_timeout_secs) {
                    if let Some(c) = client.as_mut() {
                        let _ = c.clear_activity();
                    }
                    paused_since = None;
                    pending_send_at = None;
                }
            }
        }
    }
}

fn try_connect(client: &mut Option<DiscordIpcClient>, connected: &mut bool) {
    let Some(cid) = resolve_discord_client_id(BRAGI_DISCORD_CLIENT_ID) else {
        static LOGGED_MISSING_CLIENT_ID: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !LOGGED_MISSING_CLIENT_ID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            tracing::debug!(
                "Discord Rich Presence skipped: BRAGI_DISCORD_CLIENT_ID was unset at compile time"
            );
        }
        return;
    };
    let mut ipc = DiscordIpcClient::new(cid);
    if ipc.connect().is_ok() {
        *client = Some(ipc);
        *connected = true;
    }
}

fn disconnect(client: &mut Option<DiscordIpcClient>, connected: &mut bool) {
    if let Some(mut c) = client.take() {
        let _ = c.clear_activity();
        let _ = c.close();
    }
    *connected = false;
}

fn pad_discord_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() < 2 {
        format!("{trimmed}{HANGUL_FILLER}")
    } else if trimmed.chars().count() > 128 {
        trimmed.chars().take(125).collect::<String>() + "..."
    } else {
        trimmed.to_string()
    }
}

fn build_discord_watch_url(video_id: &str) -> Option<String> {
    if crate::ytm::is_valid_youtube_id(video_id) {
        Some(format!("https://bragi.teamtom.club/listen?v={video_id}"))
    } else {
        None
    }
}

fn select_discord_large_image(thumbnail_url: &str) -> String {
    crate::ytm::sanitize_artwork_url(thumbnail_url).unwrap_or_else(|| "bragi_logo".to_string())
}

/// Resolve the 3rd-line album tooltip text (`assets.large_text`) for Discord Listening presence.
/// Omits `large_text` when playing a track without album metadata so Discord does not display a
/// duplicate `"Bragi"` line beneath `"Listening to Bragi"`.
fn resolve_discord_large_text(album: Option<&str>, is_playing: bool) -> Option<String> {
    if !is_playing {
        return Some("Paused".to_string());
    }
    album
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(pad_discord_text)
}

fn send_presence(
    client: &mut Option<DiscordIpcClient>,
    cfg: &DiscordConfig,
    track: &TrackItem,
    is_playing: bool,
    position_secs: f64,
    duration_secs: f64,
) -> bool {
    let Some(ipc) = client.as_mut() else {
        return false;
    };

    let details = pad_discord_text(&track.title);
    let state = pad_discord_text(&track.artist);
    let watch_url = build_discord_watch_url(&track.video_id);
    let large_text = resolve_discord_large_text(track.album.as_deref(), is_playing);

    let large_image = select_discord_large_image(&track.thumbnail_url);
    let mut assets = activity::Assets::new().large_image(&large_image);
    if let Some(ref text) = large_text {
        assets = assets.large_text(text);
    }

    let status_type = match cfg.status_display_type {
        DiscordStatusDisplay::App => activity::StatusDisplayType::Name,
        DiscordStatusDisplay::Artist => activity::StatusDisplayType::State,
        DiscordStatusDisplay::Title => activity::StatusDisplayType::Details,
    };

    let mut payload = activity::Activity::new()
        .activity_type(activity::ActivityType::Listening)
        .status_display_type(status_type)
        .details(&details)
        .state(&state)
        .assets(assets);

    if let Some(ref url) = watch_url {
        payload = payload.details_url(url);
    }

    if is_playing && !cfg.hide_duration_left && duration_secs > 1.0 {
        if let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) {
            let now_secs = now.as_secs_f64();
            let start = (now_secs - position_secs).max(0.0) as i64;
            let end = (start as f64 + duration_secs) as i64;
            payload = payload.timestamps(activity::Timestamps::new().start(start).end(end));
        }
    }

    if cfg.show_listen_button {
        if let Some(ref url) = watch_url {
            let buttons = vec![activity::Button::new("Listen on Bragi", url)];
            payload = payload.buttons(buttons);
        }
    }

    ipc.set_activity(payload).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_discord_client_id_ignores_empty_and_trims_valid_values() {
        assert_eq!(resolve_discord_client_id(None), None);
        assert_eq!(resolve_discord_client_id(Some("")), None);
        assert_eq!(resolve_discord_client_id(Some("   \t\n ")), None);
        assert_eq!(
            resolve_discord_client_id(Some(" 123456789012345678 ")),
            Some("123456789012345678")
        );
    }

    #[test]
    fn pad_discord_text_handles_short_ascii_and_multibyte_utf8() {
        assert_eq!(pad_discord_text("A"), format!("A{HANGUL_FILLER}"));
        assert_eq!(pad_discord_text("  X  "), format!("X{HANGUL_FILLER}"));

        // 60 CJK chars = 180 UTF-8 bytes (>128 bytes), but <128 chars — must NOT be truncated.
        let cjk_60 = "歌".repeat(60);
        assert!(cjk_60.len() > 128);
        assert_eq!(cjk_60.chars().count(), 60);
        assert_eq!(pad_discord_text(&cjk_60), cjk_60);

        // 140 chars must be truncated to 128 chars ending in "...".
        let long_140 = "a".repeat(140);
        let padded = pad_discord_text(&long_140);
        assert_eq!(padded.chars().count(), 128);
        assert!(padded.ends_with("..."));
        assert_eq!(padded, format!("{}...", "a".repeat(125)));
    }

    #[test]
    fn reconnect_backoff_throttles_repeated_connect_attempts() {
        let t0 = Instant::now();
        let backoff = Duration::from_secs(5);
        assert!(can_attempt_connect(None, t0, backoff));
        assert!(!can_attempt_connect(
            Some(t0),
            t0 + Duration::from_millis(80),
            backoff
        ));
        assert!(can_attempt_connect(
            Some(t0),
            t0 + Duration::from_secs(5),
            backoff
        ));
    }

    #[test]
    fn discord_url_helpers_reject_invalid_ids_and_non_https_artwork() {
        assert_eq!(
            build_discord_watch_url("dQw4w9WgXcQ").as_deref(),
            Some("https://bragi.teamtom.club/listen?v=dQw4w9WgXcQ")
        );
        assert_eq!(build_discord_watch_url("bad&id=1"), None);
        assert_eq!(build_discord_watch_url("../x"), None);
        assert_eq!(build_discord_watch_url(""), None);

        assert_eq!(
            select_discord_large_image("https://i.ytimg.com/vi/abc/hqdefault.jpg"),
            "https://i.ytimg.com/vi/abc/hqdefault.jpg"
        );
        assert_eq!(
            select_discord_large_image("  https://i.ytimg.com/vi/abc/hqdefault.jpg  "),
            "https://i.ytimg.com/vi/abc/hqdefault.jpg"
        );
        assert_eq!(
            select_discord_large_image("//lh3.googleusercontent.com/cover.jpg"),
            "https://lh3.googleusercontent.com/cover.jpg"
        );
        assert_eq!(
            select_discord_large_image("https://example.com/a.jpg"),
            "bragi_logo"
        );
        assert_eq!(
            select_discord_large_image("https://i.ytimg.com:8443/a.jpg"),
            "bragi_logo"
        );
        assert_eq!(
            select_discord_large_image("https://user:pass@i.ytimg.com/a.jpg"),
            "bragi_logo"
        );
        assert_eq!(
            select_discord_large_image("http://i.ytimg.com/a.jpg"),
            "bragi_logo"
        );
        assert_eq!(
            select_discord_large_image("https://127.0.0.1/img.png"),
            "bragi_logo"
        );
        assert_eq!(
            select_discord_large_image("javascript:alert(1)"),
            "bragi_logo"
        );
        assert_eq!(select_discord_large_image(""), "bragi_logo");
    }

    #[test]
    fn discord_large_text_omits_duplicate_app_name_when_album_missing() {
        assert_eq!(resolve_discord_large_text(None, true), None);
        assert_eq!(resolve_discord_large_text(Some(""), true), None);
        assert_eq!(resolve_discord_large_text(Some("   "), true), None);
        assert_eq!(
            resolve_discord_large_text(Some("Life of a DON"), true).as_deref(),
            Some("Life of a DON")
        );
        assert_eq!(
            resolve_discord_large_text(Some("Life of a DON"), false).as_deref(),
            Some("Paused")
        );
        assert_eq!(
            resolve_discord_large_text(None, false).as_deref(),
            Some("Paused")
        );
    }

    #[test]
    fn presence_send_deadline_debounces_bursts_and_enforces_min_spacing() {
        let t0 = Instant::now();
        let debounce = Duration::from_millis(600);
        let spacing = Duration::from_secs(3);

        // First send (no prior send) -> trailing debounce only
        assert_eq!(
            compute_presence_send_deadline(t0, None, debounce, spacing),
            t0 + debounce
        );

        // Update 200ms after a prior send -> deferred to respect 3s min spacing
        let t_soon = t0 + Duration::from_millis(200);
        assert_eq!(
            compute_presence_send_deadline(t_soon, Some(t0), debounce, spacing),
            t0 + spacing
        );

        // Update 4s after a prior send -> only 600ms debounce applies
        let t_later = t0 + Duration::from_secs(4);
        assert_eq!(
            compute_presence_send_deadline(t_later, Some(t0), debounce, spacing),
            t_later + debounce
        );
    }

    #[test]
    fn effective_position_advances_only_while_playing_and_clamps_to_duration() {
        let t0 = Instant::now();
        let t2 = t0 + Duration::from_secs(2);
        assert!((effective_position_secs(10.0, 120.0, true, t0, t2) - 12.0).abs() < 1e-6);
        assert!((effective_position_secs(10.0, 120.0, false, t0, t2) - 10.0).abs() < 1e-6);
        assert!((effective_position_secs(119.5, 120.0, true, t0, t2) - 120.0).abs() < 1e-6);
    }

    #[test]
    fn worker_wait_never_busy_spins_when_disconnected_with_elapsed_deadline() {
        let t0 = Instant::now();
        let backoff = Duration::from_secs(5);
        let elapsed_pending = Some(t0 + Duration::from_millis(600));

        // Regression: disconnected with elapsed pending_send_at & recent failed connect
        // must sleep for the remaining reconnect backoff instead of Duration::ZERO.
        assert_eq!(
            compute_worker_wait(
                true,
                false,
                true,
                elapsed_pending,
                Some(t0),
                t0 + Duration::from_secs(1),
                backoff
            ),
            Duration::from_secs(4)
        );

        // Once the full reconnect backoff has elapsed, wake immediately to retry once.
        assert_eq!(
            compute_worker_wait(
                true,
                false,
                true,
                elapsed_pending,
                Some(t0),
                t0 + Duration::from_secs(5),
                backoff
            ),
            Duration::ZERO
        );

        // Disconnected idle (auto_reconnect off & no pending send) sleeps full backoff even with stale last_connect_attempt.
        assert_eq!(
            compute_worker_wait(
                true,
                false,
                false,
                None,
                Some(t0),
                t0 + Duration::from_secs(20),
                backoff
            ),
            backoff
        );

        // Disabled worker always sleeps full backoff regardless of pending/last attempt.
        assert_eq!(
            compute_worker_wait(
                false,
                false,
                true,
                elapsed_pending,
                Some(t0),
                t0 + Duration::from_secs(10),
                backoff
            ),
            backoff
        );

        // Connected with future debounce deadline waits until deadline; without deadline waits full backoff.
        assert_eq!(
            compute_worker_wait(
                true,
                true,
                true,
                elapsed_pending,
                Some(t0),
                t0 + Duration::from_millis(200),
                backoff
            ),
            Duration::from_millis(400)
        );
        assert_eq!(
            compute_worker_wait(
                true,
                true,
                true,
                None,
                Some(t0),
                t0 + Duration::from_millis(200),
                backoff
            ),
            backoff
        );
    }
}
