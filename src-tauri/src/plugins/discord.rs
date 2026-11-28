use crate::config::{DiscordConfig, DiscordStatusDisplay};
use crate::models::TrackItem;
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use parking_lot::Mutex;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    let mut active_client_id = String::new();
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
                    let id_changed = new_cfg.client_id != active_client_id;
                    let was_enabled = cfg.enabled;
                    cfg = new_cfg;
                    if !cfg.enabled {
                        disconnect(&mut client, &mut connected);
                    } else if id_changed || !connected {
                        disconnect(&mut client, &mut connected);
                        let now = Instant::now();
                        if id_changed
                            || !was_enabled
                            || can_attempt_connect(last_connect_attempt, now, RECONNECT_BACKOFF)
                        {
                            last_connect_attempt = Some(now);
                            try_connect(&cfg, &mut client, &mut connected, &mut active_client_id);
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
                            try_connect(&cfg, &mut client, &mut connected, &mut active_client_id);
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
                        try_connect(&cfg, &mut client, &mut connected, &mut active_client_id);
                    }
                    if connected {
                        if let Some((ref track, playing, pos, dur)) = last_track {
                            let _ = send_presence(&mut client, &cfg, track, playing, pos, dur);
                            last_sent = Instant::now();
                        }
                    }
                }
                // Auto-clear presence after pause inactivity timeout
                if connected && cfg.clear_on_pause_timeout_secs > 0 {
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

fn try_connect(
    cfg: &DiscordConfig,
    client: &mut Option<DiscordIpcClient>,
    connected: &mut bool,
    active_id: &mut String,
) {
    let cid = cfg.client_id.trim();
    if cid.is_empty() {
        return;
    }
    let mut ipc = DiscordIpcClient::new(cid);
    if ipc.connect().is_ok() {
        *client = Some(ipc);
        *connected = true;
        *active_id = cid.to_string();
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
    let watch_url = format!("https://music.youtube.com/watch?v={}", track.video_id);
    let large_text = if !is_playing {
        "Paused".to_string()
    } else {
        track
            .album
            .as_deref()
            .filter(|a| !a.is_empty())
            .map(pad_discord_text)
            .unwrap_or_else(|| "Bragi".to_string())
    };

    let mut assets = activity::Assets::new().large_text(&large_text);
    if !track.thumbnail_url.is_empty() {
        assets = assets.large_image(&track.thumbnail_url);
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
        .details_url(&watch_url)
        .state(&state)
        .assets(assets);

    if is_playing && !cfg.hide_duration_left && duration_secs > 1.0 {
        if let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) {
            let now_secs = now.as_secs_f64();
            let start = (now_secs - position_secs).max(0.0) as i64;
            let end = (start as f64 + duration_secs) as i64;
            payload = payload.timestamps(activity::Timestamps::new().start(start).end(end));
        }
    }

    let buttons = vec![activity::Button::new("Listen on YouTube Music", &watch_url)];
    if cfg.show_listen_button {
        payload = payload.buttons(buttons);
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
}
