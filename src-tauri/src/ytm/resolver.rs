use crate::config::{CodecPreference, QualityChangerConfig, QualityPreference};
use crate::models::{AudioStreamInfo, ResolvedAudioStream};
use crate::net::{MAX_INNERTUBE_JSON_BYTES, is_valid_https_public_url, read_bounded_json};
use reqwest::Client;
use reqwest::header::{RANGE, USER_AGENT};
use rustypipe::client::RustyPipe;
use rustypipe::model::AudioCodec;
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use super::{
    ANDROID_VR_UA, IOS_UA, VISIONOS_UA, YT_PLAYER_GAPIS_URL, YT_VISITOR_ID_URL,
    is_valid_youtube_id, validate_yt_dlp_path,
};

const VISITOR_DATA_TTL: Duration = Duration::from_secs(6 * 3600);
static VISITOR_DATA_CACHE: OnceLock<RwLock<Option<(Instant, String)>>> = OnceLock::new();

fn read_fresh_visitor_data(slot: &Option<(Instant, String)>, now: Instant) -> Option<String> {
    slot.as_ref()
        .filter(|(ts, _)| now.saturating_duration_since(*ts) < VISITOR_DATA_TTL)
        .map(|(_, val)| val.clone())
}

async fn clear_visitor_data_cache_if_matches(stale: Option<&str>) {
    let Some(stale_val) = stale else {
        return;
    };
    if let Some(lock) = VISITOR_DATA_CACHE.get() {
        let mut guard = lock.write().await;
        if guard
            .as_ref()
            .is_some_and(|(_, cached)| cached == stale_val)
        {
            *guard = None;
        }
    }
}

pub(super) async fn get_or_fetch_visitor_data(http: &Client) -> Option<String> {
    let lock = VISITOR_DATA_CACHE.get_or_init(|| RwLock::new(None));
    let has_expired = {
        let guard = lock.read().await;
        if let Some(cached) = read_fresh_visitor_data(&guard, Instant::now()) {
            return Some(cached);
        }
        guard.is_some()
    };
    if has_expired {
        let mut guard = lock.write().await;
        if guard
            .as_ref()
            .is_some_and(|(ts, _)| ts.elapsed() >= VISITOR_DATA_TTL)
        {
            *guard = None;
        }
    }

    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250401.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let resp = http
        .post(YT_VISITOR_ID_URL)
        .json(&body)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success())?;
    let val: Value = read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES)
        .await
        .ok()?;
    let fetched = val
        .pointer("/responseContext/visitorData")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)?;

    *lock.write().await = Some((Instant::now(), fetched.clone()));
    Some(fetched)
}

#[derive(Clone, Copy)]
pub(super) enum InnertubePlayerClient {
    VisionOs,
    VisionOsLegacy,
    AndroidVr,
    Ios,
}

impl InnertubePlayerClient {
    pub(super) fn client_payload(self) -> (Value, &'static str, &'static str) {
        match self {
            InnertubePlayerClient::VisionOs => (
                json!({
                    "clientName": "VISIONOS",
                    "clientVersion": "1.02",
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice17,1",
                    "osName": "visionOS",
                    "osVersion": "26.5.23O471",
                    "hl": "en",
                    "gl": "US"
                }),
                VISIONOS_UA,
                "innertube-visionos",
            ),
            InnertubePlayerClient::VisionOsLegacy => (
                json!({
                    "clientName": "VISIONOS",
                    "clientVersion": "0.1",
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice14,1",
                    "osName": "visionOS",
                    "osVersion": "1.3.21O771",
                    "hl": "en",
                    "gl": "US"
                }),
                VISIONOS_UA,
                "innertube-visionos-legacy",
            ),
            InnertubePlayerClient::AndroidVr => (
                json!({
                    "clientName": "ANDROID_VR",
                    "clientVersion": "1.65.10",
                    "deviceMake": "Oculus",
                    "deviceModel": "Quest 3",
                    "androidSdkVersion": 32,
                    "osName": "Android",
                    "osVersion": "12L",
                    "hl": "en",
                    "gl": "US"
                }),
                ANDROID_VR_UA,
                "innertube-vr",
            ),
            InnertubePlayerClient::Ios => (
                json!({
                    "clientName": "IOS",
                    "clientVersion": "20.10.4",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                }),
                IOS_UA,
                "innertube-ios",
            ),
        }
    }
}

pub(super) async fn post_innertube_player(
    http: &Client,
    video_id: &str,
    client_kind: InnertubePlayerClient,
    visitor_data: Option<&str>,
    timeout: Duration,
) -> Result<(Value, &'static str, &'static str), String> {
    let (mut client_obj, ua, source_label) = client_kind.client_payload();

    if let Some(vd) = visitor_data {
        client_obj["visitorData"] = json!(vd);
    }

    let body = json!({
        "videoId": video_id,
        "context": { "client": client_obj },
        "contentCheckOk": true,
        "racyCheckOk": true
    });

    let mut req = http
        .post(YT_PLAYER_GAPIS_URL)
        .header(USER_AGENT, ua)
        .json(&body);
    if let Some(vd) = visitor_data {
        req = req.header("X-Goog-Visitor-Id", vd);
    }

    let resp = req
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| format!("{source_label} network error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("{source_label} HTTP {}", resp.status()));
    }

    let val = read_bounded_json(resp, MAX_INNERTUBE_JSON_BYTES)
        .await
        .map_err(|e| format!("{source_label} json error: {e}"))?;

    Ok((val, ua, source_label))
}

pub(super) async fn resolve_via_innertube_client(
    http: &Client,
    video_id: &str,
    client_kind: InnertubePlayerClient,
    visitor_data: Option<&str>,
) -> Result<Vec<ResolvedAudioStream>, String> {
    let (val, ua, source_label) = post_innertube_player(
        http,
        video_id,
        client_kind,
        visitor_data,
        Duration::from_secs(7),
    )
    .await?;

    let streams = parse_innertube_player_audio_streams(&val, source_label, Some(ua));
    if streams.is_empty() {
        let reason = val
            .pointer("/playabilityStatus/reason")
            .and_then(|v| v.as_str())
            .unwrap_or("no direct audio streams");
        return Err(format!("{source_label}: {reason}"));
    }

    Ok(streams)
}

/// Extract playable Opus and AAC-LC adaptive audio streams from an InnerTube `/player` JSON payload.
pub fn parse_innertube_player_audio_streams(
    val: &Value,
    source_label: &str,
    user_agent: Option<&str>,
) -> Vec<ResolvedAudioStream> {
    let Some(formats) = val
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    let video_len_secs = val
        .pointer("/videoDetails/lengthSeconds")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| v.as_f64())
        })
        .unwrap_or(0.0);

    let player_loudness_db = val
        .pointer("/playerConfig/audioConfig/loudnessDb")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && (-60.0..=30.0).contains(v))
        .map(|v| v as f32);

    let mut primary = Vec::new();
    let mut he_aac_fallback = Vec::new();

    for f in formats {
        let Some(url) = f
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| is_valid_https_public_url(u))
        else {
            continue;
        };
        let Some(mime) = f.get("mimeType").and_then(|v| v.as_str()) else {
            continue;
        };
        if !mime.starts_with("audio/") {
            continue;
        }

        let is_opus = mime.contains("opus");
        let is_aac = mime.contains("mp4a");
        if !is_opus && !is_aac {
            continue;
        }
        let is_he_aac = mime.contains("mp4a.40.5");

        let codec_str = if is_opus { "OPUS" } else { "AAC" };
        let avg_br = f
            .get("averageBitrate")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let max_br = f.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
        let bitrate_kbps = ((avg_br.max(max_br) / 1000) as u32).max(32);
        let sample_rate = f
            .get("audioSampleRate")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u32>().ok())
                    .or_else(|| v.as_u64().map(|n| n as u32))
            })
            .unwrap_or(if is_opus { 48_000 } else { 44_100 });
        let itag = f.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let content_length = f
            .get("contentLength")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .unwrap_or(0);
        let format_dur_secs = f
            .get("approxDurationMs")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| v.as_f64())
            })
            .map(|ms| ms / 1000.0)
            .filter(|&secs| secs > 1.0)
            .unwrap_or(video_len_secs);
        let loudness_db = f
            .get("loudnessDb")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && (-60.0..=30.0).contains(v))
            .map(|v| v as f32)
            .or(player_loudness_db);

        let stream = ResolvedAudioStream {
            info: AudioStreamInfo {
                itag,
                codec: codec_str.into(),
                bitrate_kbps,
                sample_rate,
                quality_label: format!("{codec_str} • {bitrate_kbps} kbps"),
                source: source_label.into(),
            },
            url: url.to_string(),
            content_length,
            mime_type: mime.to_string(),
            user_agent: user_agent.map(str::to_string),
            duration_secs: format_dur_secs,
            loudness_db,
        };

        if is_he_aac {
            he_aac_fallback.push(stream);
        } else {
            primary.push(stream);
        }
    }

    if !primary.is_empty() {
        primary
    } else {
        he_aac_fallback
    }
}

pub(super) enum TailProbeError {
    HttpStatus(reqwest::StatusCode),
    Network(reqwest::Error),
}

/// Pre-flight check on the tail 4 KB of a stream URL to catch YouTube GVS PO-token 403 cutoffs
/// (where byte 0..65535 returns 206 but middle/tail ranges return 403 Forbidden).
pub(super) async fn verify_tail_range_playable(
    http: &Client,
    url: &str,
    content_length: u64,
    user_agent: Option<&str>,
    timeout: Duration,
) -> Result<(), TailProbeError> {
    let range_header = if content_length > 4096 {
        let start = content_length - 4096;
        let end = content_length - 1;
        format!("bytes={start}-{end}")
    } else {
        "bytes=0-4095".to_string()
    };

    let mut req = http.get(url).header(RANGE, range_header).timeout(timeout);
    if let Some(ua) = user_agent {
        req = req.header(USER_AGENT, ua);
    }

    match req.send().await {
        Ok(resp) => {
            if resp.status().is_success() || resp.status().as_u16() == 206 {
                Ok(())
            } else {
                Err(TailProbeError::HttpStatus(resp.status()))
            }
        }
        Err(e) => Err(TailProbeError::Network(e)),
    }
}

async fn verify_stream_tail_playable(http: &Client, stream: &ResolvedAudioStream) -> bool {
    match verify_tail_range_playable(
        http,
        &stream.url,
        stream.content_length,
        stream.user_agent.as_deref(),
        Duration::from_secs(6),
    )
    .await
    {
        Ok(()) => true,
        Err(TailProbeError::HttpStatus(status)) => {
            tracing::warn!(
                "Stream tail pre-flight rejected ({}) for source={} itag={}",
                status,
                stream.info.source,
                stream.info.itag
            );
            false
        }
        Err(TailProbeError::Network(e)) => {
            tracing::warn!(
                "Stream tail pre-flight network error for source={} itag={}: {e}",
                stream.info.source,
                stream.info.itag
            );
            false
        }
    }
}

async fn select_verified_stream(
    http: &Client,
    mut tier_streams: Vec<ResolvedAudioStream>,
    quality_cfg: &QualityChangerConfig,
) -> Option<(ResolvedAudioStream, Vec<AudioStreamInfo>)> {
    if tier_streams.is_empty() {
        return None;
    }
    tier_streams.sort_by_key(|a| std::cmp::Reverse(a.info.bitrate_kbps));
    let available_infos: Vec<AudioStreamInfo> =
        tier_streams.iter().map(|c| c.info.clone()).collect();

    let primary = pick_preferred_stream(&tier_streams, quality_cfg)?;
    if verify_stream_tail_playable(http, &primary).await {
        return Some((primary, available_infos));
    }

    // If the preferred codec (e.g. Opus) was 403-gated, try the best alternate codec in the same tier
    if let Some(alt) = tier_streams
        .iter()
        .find(|c| !c.info.codec.eq_ignore_ascii_case(&primary.info.codec))
        .cloned()
    {
        if verify_stream_tail_playable(http, &alt).await {
            return Some((alt, available_infos));
        }
    }

    None
}

/// Resolve all adaptive audio streams for `video_id` using a verified multi-tier pure-Rust cascade:
/// 1. Direct InnerTube `VISIONOS` 1.02 + cached `visitorData` (full 206 Opus 48kHz + AAC-LC)
/// 2. Direct InnerTube `VISIONOS` 0.1 fallback
/// 3. Direct InnerTube `ANDROID_VR` 1.65 + `visitorData`
/// 4. Direct InnerTube `IOS` 20.10 + `visitorData`
/// 5. `rustypipe` unauthenticated → authenticated fallback
/// 6. Optional `yt-dlp` fallback (only if enabled and installed)
///
/// Every tier runs a 4 KB tail-range pre-flight check so 403-gated streams automatically fall through.
pub async fn resolve_audio_streams(
    http: &Client,
    rp: &RustyPipe,
    video_id: &str,
    quality_cfg: &QualityChangerConfig,
    is_logged_in: bool,
) -> Result<(ResolvedAudioStream, Vec<AudioStreamInfo>), String> {
    let visitor_data = get_or_fetch_visitor_data(http).await;

    // Tiers 1–4: Direct InnerTube clients with tail-range verification
    for client_kind in [
        InnertubePlayerClient::VisionOs,
        InnertubePlayerClient::VisionOsLegacy,
        InnertubePlayerClient::AndroidVr,
        InnertubePlayerClient::Ios,
    ] {
        if let Ok(tier_streams) =
            resolve_via_innertube_client(http, video_id, client_kind, visitor_data.as_deref()).await
        {
            if let Some(verified) = select_verified_stream(http, tier_streams, quality_cfg).await {
                return Ok(verified);
            }
        }
    }

    // Evict cached visitorData if all 4 direct InnerTube tiers failed so the next resolve refreshes it.
    clear_visitor_data_cache_if_matches(visitor_data.as_deref()).await;

    // Tier 5: RustyPipe unauthenticated first, then authenticated for private/age-gated tracks
    {
        let mut player_res = rp.query().player(video_id).await;
        if player_res.is_err() && is_logged_in {
            player_res = rp.query().authenticated().player(video_id).await;
        }

        if let Ok(player) = player_res {
            let mut rp_candidates = Vec::new();
            for s in player.audio_streams {
                if !is_valid_https_public_url(&s.url) {
                    continue;
                }
                let codec_str = match s.codec {
                    AudioCodec::Opus => "OPUS",
                    AudioCodec::Mp4a => "AAC",
                    _ => continue,
                };
                let bitrate_kbps = (s.average_bitrate.max(s.bitrate) / 1000).max(32);
                let sample_rate = if codec_str == "OPUS" { 48_000 } else { 44_100 };
                let quality_label = format!("{codec_str} • {bitrate_kbps} kbps");

                let rp_dur = s
                    .duration_ms
                    .map(|ms| ms as f64 / 1000.0)
                    .filter(|&d| d > 1.0)
                    .unwrap_or(player.details.duration as f64);

                rp_candidates.push(ResolvedAudioStream {
                    info: AudioStreamInfo {
                        itag: s.itag,
                        codec: codec_str.into(),
                        bitrate_kbps,
                        sample_rate,
                        quality_label,
                        source: "rustypipe".into(),
                    },
                    url: s.url,
                    content_length: s.size,
                    mime_type: s.mime,
                    user_agent: None,
                    duration_secs: rp_dur,
                    loudness_db: None,
                });
            }
            if let Some(verified) = select_verified_stream(http, rp_candidates, quality_cfg).await {
                return Ok(verified);
            }
        }
    }

    // Tier 6: Optional yt-dlp fallback
    if quality_cfg.yt_dlp_fallback {
        if let Ok(mut fallback_streams) =
            resolve_via_yt_dlp(video_id, &quality_cfg.yt_dlp_path).await
        {
            fallback_streams.sort_by_key(|a| std::cmp::Reverse(a.info.bitrate_kbps));
            let available_infos: Vec<AudioStreamInfo> =
                fallback_streams.iter().map(|c| c.info.clone()).collect();
            if let Some(chosen) = pick_preferred_stream(&fallback_streams, quality_cfg) {
                return Ok((chosen, available_infos));
            }
        }
    }

    Err("Unable to resolve a playable audio stream from YouTube Music (all clients returned 403 or unavailable; enable yt-dlp fallback in Settings if needed)".into())
}

pub fn pick_preferred_stream(
    candidates: &[ResolvedAudioStream],
    cfg: &QualityChangerConfig,
) -> Option<ResolvedAudioStream> {
    if candidates.is_empty() {
        return None;
    }

    let codec_filtered: Vec<&ResolvedAudioStream> = match cfg.codec_preference {
        CodecPreference::Opus => candidates
            .iter()
            .filter(|c| c.info.codec.eq_ignore_ascii_case("OPUS"))
            .collect(),
        CodecPreference::Aac => candidates
            .iter()
            .filter(|c| c.info.codec.eq_ignore_ascii_case("AAC"))
            .collect(),
        CodecPreference::Auto => candidates.iter().collect(),
    };

    let pool: Vec<&ResolvedAudioStream> = if codec_filtered.is_empty() {
        candidates.iter().collect()
    } else {
        codec_filtered
    };

    let selected = match cfg.preference {
        QualityPreference::Auto | QualityPreference::Best => pool.first().copied(),
        QualityPreference::High => pool
            .iter()
            .find(|c| c.info.bitrate_kbps >= 120 && c.info.bitrate_kbps <= 200)
            .copied()
            .or_else(|| pool.first().copied()),
        QualityPreference::Medium => pool
            .iter()
            .min_by_key(|c| (c.info.bitrate_kbps as i32 - 128).abs())
            .copied(),
        QualityPreference::Low => pool.last().copied(),
    };

    selected.cloned().or_else(|| candidates.first().cloned())
}

const MAX_YT_DLP_STDOUT_BYTES: usize = 4 * 1024 * 1024;

async fn read_bounded_stdout<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    use tokio::io::AsyncReadExt;

    let mut buf = Vec::new();
    reader
        .take(max_bytes.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .await
        .map_err(|e| format!("yt-dlp stdout read error: {e}"))?;

    if buf.len() > max_bytes {
        return Err(format!("yt-dlp output exceeded {max_bytes} byte limit"));
    }

    Ok(buf)
}

async fn resolve_via_yt_dlp(
    video_id: &str,
    custom_path: &str,
) -> Result<Vec<ResolvedAudioStream>, String> {
    if !is_valid_youtube_id(video_id) {
        return Err("Invalid video ID".into());
    }
    let validated = validate_yt_dlp_path(custom_path)?;
    let bin_path = super::resolve_yt_dlp_executable(&validated)?;

    let url = format!("https://music.youtube.com/watch?v={video_id}");
    let mut cmd = tokio::process::Command::new(&bin_path);
    cmd.args([
        "--ignore-config",
        "--no-netrc",
        "--no-exec",
        "-J",
        "--no-playlist",
        "--no-warnings",
        "--",
        &url,
    ])
    .env("YTDLP_NO_PLUGINS", "1")
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null())
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("yt-dlp not available: {e}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "yt-dlp stdout pipe unavailable".to_string())?;

    let (stdout_bytes, status) = tokio::time::timeout(Duration::from_secs(15), async {
        let bytes = match read_bounded_stdout(stdout, MAX_YT_DLP_STDOUT_BYTES).await {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = child.kill().await;
                return Err(err);
            }
        };
        let status = child
            .wait()
            .await
            .map_err(|e| format!("yt-dlp wait failed: {e}"))?;
        Ok((bytes, status))
    })
    .await
    .map_err(|_| "yt-dlp timed out after 15s".to_string())??;

    if !status.success() {
        return Err("yt-dlp exited with error".into());
    }

    let json: Value =
        serde_json::from_slice(&stdout_bytes).map_err(|e| format!("yt-dlp json parse: {e}"))?;
    let formats = json
        .get("formats")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "no formats in yt-dlp output".to_string())?;

    let yt_dlp_dur = json.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let mut out = Vec::new();
    for f in formats {
        let vcodec = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
        let acodec = f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none");
        if vcodec != "none" || acodec == "none" {
            continue;
        }
        let Some(stream_url) = f
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| is_valid_https_public_url(u))
        else {
            continue;
        };
        let codec_label = if acodec.contains("opus") {
            "OPUS"
        } else if acodec.contains("mp4a") || acodec.contains("aac") {
            "AAC"
        } else {
            continue;
        };
        let abr = f.get("abr").and_then(|v| v.as_f64()).unwrap_or(128.0) as u32;
        let itag = f
            .get("format_id")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let filesize = f
            .get("filesize")
            .or_else(|| f.get("filesize_approx"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let mime = if codec_label == "OPUS" {
            "audio/webm"
        } else {
            "audio/mp4"
        };

        out.push(ResolvedAudioStream {
            info: AudioStreamInfo {
                itag,
                codec: codec_label.into(),
                bitrate_kbps: abr.max(32),
                sample_rate: if codec_label == "OPUS" {
                    48_000
                } else {
                    44_100
                },
                quality_label: format!("{codec_label} • {} kbps (yt-dlp)", abr.max(32)),
                source: "yt-dlp".into(),
            },
            url: stream_url.to_string(),
            content_length: filesize,
            mime_type: mime.into(),
            user_agent: None,
            duration_secs: yt_dlp_dur,
            loudness_db: None,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_stream(itag: u32, codec: &str, bitrate_kbps: u32) -> ResolvedAudioStream {
        ResolvedAudioStream {
            info: AudioStreamInfo {
                itag,
                codec: codec.into(),
                bitrate_kbps,
                sample_rate: if codec == "OPUS" { 48_000 } else { 44_100 },
                quality_label: format!("{codec} • {bitrate_kbps} kbps"),
                source: "rustypipe".into(),
            },
            url: format!("https://example.invalid/{itag}"),
            content_length: 1_000_000,
            mime_type: if codec == "OPUS" {
                "audio/webm".into()
            } else {
                "audio/mp4".into()
            },
            user_agent: None,
            duration_secs: 180.0,
            loudness_db: None,
        }
    }

    #[test]
    fn pick_preferred_stream_respects_codec_and_quality_tiers() {
        // Sorted descending by bitrate_kbps, matching resolve_audio_stream's invariant.
        let candidates = vec![
            make_stream(251, "OPUS", 256),
            make_stream(141, "AAC", 256),
            make_stream(250, "OPUS", 160),
            make_stream(140, "AAC", 128),
            make_stream(249, "OPUS", 64),
        ];

        let cfg = |preference, codec_preference| QualityChangerConfig {
            preference,
            codec_preference,
            ..QualityChangerConfig::default()
        };

        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Best, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            251
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::High, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            250
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Medium, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            140
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Low, CodecPreference::Auto)
            )
            .unwrap()
            .info
            .itag,
            249
        );

        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Best, CodecPreference::Opus)
            )
            .unwrap()
            .info
            .itag,
            251
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Best, CodecPreference::Aac)
            )
            .unwrap()
            .info
            .itag,
            141
        );
        assert_eq!(
            pick_preferred_stream(
                &candidates,
                &cfg(QualityPreference::Low, CodecPreference::Aac)
            )
            .unwrap()
            .info
            .itag,
            140
        );

        // Falls back to remaining candidates when preferred codec is absent.
        let opus_only = vec![make_stream(251, "OPUS", 256), make_stream(249, "OPUS", 64)];
        assert_eq!(
            pick_preferred_stream(
                &opus_only,
                &cfg(QualityPreference::Best, CodecPreference::Aac)
            )
            .unwrap()
            .info
            .itag,
            251
        );

        // Empty slice returns None rather than panicking.
        assert!(
            pick_preferred_stream(&[], &cfg(QualityPreference::Best, CodecPreference::Auto))
                .is_none()
        );
    }

    #[test]
    fn parses_innertube_player_audio_streams_and_deprioritizes_he_aac() {
        let sample = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "lengthSeconds": "176" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 139,
                        "url": "https://cdn.example/139",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.5\"",
                        "averageBitrate": 48800,
                        "bitrate": 50152,
                        "audioSampleRate": "22050",
                        "contentLength": "1300631",
                        "approxDurationMs": "176420"
                    },
                    {
                        "itag": 140,
                        "url": "https://cdn.example/140",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "averageBitrate": 129502,
                        "bitrate": 130677,
                        "audioSampleRate": "44100",
                        "contentLength": "3449447"
                    },
                    {
                        "itag": 251,
                        "url": "https://cdn.example/251",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "averageBitrate": 128930,
                        "bitrate": 136544,
                        "audioSampleRate": "48000",
                        "contentLength": "3433755",
                        "approxDurationMs": "176420"
                    },
                    {
                        "itag": 137,
                        "url": "https://cdn.example/video",
                        "mimeType": "video/mp4; codecs=\"avc1.640028\""
                    }
                ]
            }
        });

        let streams =
            parse_innertube_player_audio_streams(&sample, "innertube-visionos", Some(VISIONOS_UA));
        assert_eq!(streams.len(), 2);
        assert!(streams.iter().all(|s| s.info.itag != 139));
        let opus = streams.iter().find(|s| s.info.itag == 251).expect("opus");
        assert_eq!(opus.info.codec, "OPUS");
        assert_eq!(opus.info.sample_rate, 48_000);
        assert_eq!(opus.content_length, 3_433_755);
        assert_eq!(opus.user_agent.as_deref(), Some(VISIONOS_UA));
        assert!((opus.duration_secs - 176.42).abs() < 0.01);
        let aac = streams.iter().find(|s| s.info.itag == 140).expect("aac");
        assert_eq!(aac.info.codec, "AAC");
        assert_eq!(aac.info.sample_rate, 44_100);
        assert!((aac.duration_secs - 176.0).abs() < 0.01);
    }

    #[test]
    fn skips_non_https_and_loopback_audio_stream_urls() {
        let sample = json!({
            "videoDetails": { "lengthSeconds": "120" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 251,
                        "url": "http://cdn.example/insecure",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 128000
                    },
                    {
                        "itag": 250,
                        "url": "https://127.0.0.1/loopback",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 128000
                    },
                    {
                        "itag": 140,
                        "url": "https://rr1.googlevideo.com/valid-audio",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128000
                    }
                ]
            }
        });

        let streams =
            parse_innertube_player_audio_streams(&sample, "innertube-visionos", Some(VISIONOS_UA));
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].info.itag, 140);
        assert_eq!(streams[0].url, "https://rr1.googlevideo.com/valid-audio");
    }

    #[tokio::test]
    async fn read_bounded_stdout_accepts_within_limit_and_rejects_oversized_payload() {
        let ok = read_bounded_stdout(&b"{\"ok\":true}"[..], 64)
            .await
            .expect("payload within limit should succeed");
        assert_eq!(ok, b"{\"ok\":true}");

        let oversized = vec![b'x'; 65];
        let err = read_bounded_stdout(oversized.as_slice(), 64)
            .await
            .expect_err("payload exceeding limit should fail");
        assert!(
            err.contains("exceeded"),
            "expected error mentioning exceeded limit, got: {err}"
        );
    }

    #[test]
    fn parses_player_loudness_db_and_ignores_out_of_range_values() {
        let with_loudness = json!({
            "playerConfig": { "audioConfig": { "loudnessDb": 4.5 } },
            "videoDetails": { "lengthSeconds": "180" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 251,
                        "url": "https://cdn.example/251",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 128000
                    },
                    {
                        "itag": 140,
                        "url": "https://cdn.example/140",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128000,
                        "loudnessDb": -2.25
                    }
                ]
            }
        });
        let streams = parse_innertube_player_audio_streams(&with_loudness, "test", None);
        assert_eq!(streams.len(), 2);
        let opus = streams.iter().find(|s| s.info.itag == 251).unwrap();
        assert_eq!(opus.loudness_db, Some(4.5));
        let aac = streams.iter().find(|s| s.info.itag == 140).unwrap();
        assert_eq!(aac.loudness_db, Some(-2.25));

        let missing_loudness = json!({
            "videoDetails": { "lengthSeconds": "180" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 251,
                        "url": "https://cdn.example/251",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 128000
                    }
                ]
            }
        });
        let streams_missing = parse_innertube_player_audio_streams(&missing_loudness, "test", None);
        assert_eq!(streams_missing.len(), 1);
        assert_eq!(streams_missing[0].loudness_db, None);

        let extreme_loudness = json!({
            "playerConfig": { "audioConfig": { "loudnessDb": 999.0 } },
            "videoDetails": { "lengthSeconds": "180" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 251,
                        "url": "https://cdn.example/251",
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "bitrate": 128000
                    },
                    {
                        "itag": 140,
                        "url": "https://cdn.example/140",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128000,
                        "loudnessDb": -120.0
                    }
                ]
            }
        });
        let streams_extreme = parse_innertube_player_audio_streams(&extreme_loudness, "test", None);
        assert_eq!(streams_extreme.len(), 2);
        assert!(streams_extreme.iter().all(|s| s.loudness_db.is_none()));
    }

    #[test]
    fn visitor_data_cache_expires_after_6_hour_ttl() {
        let t0 = Instant::now();
        let slot = Some((t0, "visitor-token-123".to_string()));
        assert_eq!(
            read_fresh_visitor_data(&slot, t0 + Duration::from_secs(5 * 3600)).as_deref(),
            Some("visitor-token-123")
        );
        assert_eq!(read_fresh_visitor_data(&slot, t0 + VISITOR_DATA_TTL), None);
    }
}
