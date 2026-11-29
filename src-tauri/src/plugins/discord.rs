use crate::config::{DiscordConfig, DiscordStatusDisplay};
use crate::models::TrackItem;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BRAGI_DISCORD_CLIENT_ID: &str = match option_env!("BRAGI_DISCORD_CLIENT_ID") {
    Some(id) => id,
    None => "1576166951779049622",
};
const PROGRESS_THROTTLE: Duration = Duration::from_secs(15);
const RECONNECT_BACKOFF: Duration = Duration::from_secs(5);
const HANGUL_FILLER: &str = "\u{3164}";

fn can_attempt_connect(last_attempt: Option<Instant>, now: Instant, backoff: Duration) -> bool {
    match last_attempt {
        None => true,
        Some(prev) => now.saturating_duration_since(prev) >= backoff,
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

fn run_discord_worker(mut cfg: DiscordConfig, rx: mpsc::Receiver<DiscordCommand>) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut connected = false;
    let mut last_track: Option<(TrackItem, bool, f64, f64)> = None;
    let mut last_sent = Instant::now()
        .checked_sub(PROGRESS_THROTTLE)
        .unwrap_or_else(Instant::now);
    let mut last_connect_attempt: Option<Instant> = None;
    let mut paused_since: Option<Instant> = None;

    loop {
        match rx.recv_timeout(RECONNECT_BACKOFF) {
            Ok(cmd) => match cmd {
                DiscordCommand::Shutdown => {
                    disconnect(&mut client, &mut connected);
                    break;
                }
                DiscordCommand::UpdateConfig(new_cfg) => {
                    let was_enabled = cfg.enabled;
                    cfg = new_cfg;
                    if !cfg.enabled {
                        disconnect(&mut client, &mut connected);
                    } else if !connected {
                        let now = Instant::now();
                        if !was_enabled
                            || can_attempt_connect(last_connect_attempt, now, RECONNECT_BACKOFF)
                        {
                            last_connect_attempt = Some(now);
                            try_connect(&mut client, &mut connected);
                        }
                    }
                    if connected {
                        if let Some((ref track, playing, pos, dur)) = last_track {
                            if !send_presence(&mut client, &cfg, track, playing, pos, dur) {
                                disconnect(&mut client, &mut connected);
                            }
                            last_sent = Instant::now();
                        }
                    }
                }
                DiscordCommand::Clear => {
                    last_track = None;
                    paused_since = None;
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
                        Some((prev, prev_playing, prev_pos, _)) => {
                            prev.video_id != track.video_id
                                || *prev_playing != is_playing
                                || (position_secs - *prev_pos).abs() > 3.5
                        }
                    };

                    if !is_playing {
                        if paused_since.is_none() {
                            paused_since = Some(Instant::now());
                        }
                    } else {
                        paused_since = None;
                    }

                    last_track = Some((track.clone(), is_playing, position_secs, duration_secs));

                    if !cfg.enabled {
                        continue;
                    }
                    if !connected {
                        let now = Instant::now();
                        if can_attempt_connect(last_connect_attempt, now, RECONNECT_BACKOFF) {
                            last_connect_attempt = Some(now);
                            try_connect(&mut client, &mut connected);
                        }
                    }
                    if connected && (changed || last_sent.elapsed() >= PROGRESS_THROTTLE) {
                        if !send_presence(
                            &mut client,
                            &cfg,
                            &track,
                            is_playing,
                            position_secs,
                            duration_secs,
                        ) {
                            disconnect(&mut client, &mut connected);
                        } else {
                            last_sent = Instant::now();
                        }
                    }
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !cfg.enabled {
                    continue;
                }
                if !connected && cfg.auto_reconnect {
                    let now = Instant::now();
                    if can_attempt_connect(last_connect_attempt, now, RECONNECT_BACKOFF) {
                        last_connect_attempt = Some(now);
                        try_connect(&mut client, &mut connected);
                    }
                    if connected {
                        if let Some((ref track, playing, pos, dur)) = last_track {
                            let _ = send_presence(&mut client, &cfg, track, playing, pos, dur);
                            last_sent = Instant::now();
                        }
                    }
                }
                // Auto-clear presence after pause inactivity timeout
                if connected && cfg.activity_timeout_enabled && cfg.clear_on_pause_timeout_secs > 0
                {
                    if let Some(since) = paused_since {
                        if since.elapsed() >= Duration::from_secs(cfg.clear_on_pause_timeout_secs) {
                            if let Some(c) = client.as_mut() {
                                let _ = c.clear_activity();
                            }
                            paused_since = None;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                disconnect(&mut client, &mut connected);
                break;
            }
        }
    }
}

fn try_connect(client: &mut Option<DiscordIpcClient>, connected: &mut bool) {
    let cid = BRAGI_DISCORD_CLIENT_ID.trim();
    if cid.is_empty() {
        return;
    }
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
        Some(format!("https://music.youtube.com/watch?v={video_id}"))
    } else {
        None
    }
}

fn select_discord_large_image(thumbnail_url: &str) -> &str {
    let trimmed = thumbnail_url.trim();
    if crate::ytm::is_valid_https_stream_url(trimmed) {
        trimmed
    } else {
        "bragi_logo"
    }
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
    let mut assets = activity::Assets::new().large_image(large_image);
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
            let buttons = vec![activity::Button::new("Listen on YouTube Music", url)];
            payload = payload.buttons(buttons);
        }
    }

    ipc.set_activity(payload).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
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
}
