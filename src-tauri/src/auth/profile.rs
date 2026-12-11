use super::cookies::{YTM_WEB_CLIENT_VERSION, build_web_remix_auth_headers};
use crate::models::AuthState;
use crate::ytm::{MAX_INNERTUBE_JSON_BYTES, read_bounded_json_value};
use reqwest::Client;
use rustypipe::client::RustyPipe;
use serde_json::{Value, json};

const TV_USER_AGENT: &str = "Mozilla/5.0 (SMART-TV; Linux; Tizen 5.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/5.0 NativeTVAds Safari/538.1";
const TV_CLIENT_VERSION: &str = "7.20241211.14.00";

#[derive(Debug, Clone)]
pub enum WebRemixProfileCheck {
    Authenticated(AuthState),
    Unauthorized,
    TransientError,
}

pub(crate) fn classify_account_menu_status(
    status: reqwest::StatusCode,
) -> Option<WebRemixProfileCheck> {
    if status.is_success() {
        None
    } else if status.as_u16() == 401 || status.as_u16() == 403 {
        Some(WebRemixProfileCheck::Unauthorized)
    } else {
        Some(WebRemixProfileCheck::TransientError)
    }
}

/// Check the user's YouTube Music session via `music.youtube.com/youtubei/v1/account/account_menu`,
/// distinguishing explicit rejection (`Unauthorized`) from offline / transient server errors.
pub async fn check_web_remix_profile(http: &Client, cookie: &str) -> WebRemixProfileCheck {
    let Ok(headers) = build_web_remix_auth_headers(cookie) else {
        return WebRemixProfileCheck::Unauthorized;
    };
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

    let resp = match http
        .post("https://music.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false")
        .headers(headers)
        .json(&body)
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => {
            tracing::warn!("WEB_REMIX account_menu request failed (network/timeout): {err}");
            return WebRemixProfileCheck::TransientError;
        }
    };

    if let Some(verdict) = classify_account_menu_status(resp.status()) {
        tracing::warn!("WEB_REMIX account_menu returned HTTP {}", resp.status());
        return verdict;
    }

    let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await else {
        return WebRemixProfileCheck::TransientError;
    };
    match parse_account_menu_profile(&val) {
        Some(profile) => WebRemixProfileCheck::Authenticated(profile),
        None => WebRemixProfileCheck::Unauthorized,
    }
}

/// Resolve the user's real Google / YouTube Music profile directly via `music.youtube.com/youtubei/v1/account/account_menu`
/// using `WEB_REMIX` + `SAPISIDHASH` cookie authentication.
pub async fn fetch_web_remix_profile(http: &Client, cookie: &str) -> Option<AuthState> {
    match check_web_remix_profile(http, cookie).await {
        WebRemixProfileCheck::Authenticated(profile) => Some(profile),
        WebRemixProfileCheck::Unauthorized | WebRemixProfileCheck::TransientError => None,
    }
}

pub(crate) async fn build_authenticated_state(http: &Client, rp: &RustyPipe) -> AuthState {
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

fn normalize_avatar_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return None;
    }
    let host = parsed
        .host_str()?
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_string();
    let allowed = host == "googleusercontent.com"
        || host.ends_with(".googleusercontent.com")
        || host == "ggpht.com"
        || host.ends_with(".ggpht.com")
        || host == "ytimg.com"
        || host.ends_with(".ytimg.com");
    if !allowed {
        return None;
    }
    Some(parsed.into())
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
            if let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await {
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
            if let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await {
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
            if let Ok(val) = read_bounded_json_value(resp, MAX_INNERTUBE_JSON_BYTES).await {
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
        assert_eq!(
            prof.avatar_url.as_deref(),
            Some("https://yt3.ggpht.com/avatar.jpg")
        );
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

    #[test]
    fn account_menu_status_distinguishes_unauthorized_from_transient_errors() {
        assert!(classify_account_menu_status(reqwest::StatusCode::OK).is_none());
        assert!(matches!(
            classify_account_menu_status(reqwest::StatusCode::UNAUTHORIZED),
            Some(WebRemixProfileCheck::Unauthorized)
        ));
        assert!(matches!(
            classify_account_menu_status(reqwest::StatusCode::FORBIDDEN),
            Some(WebRemixProfileCheck::Unauthorized)
        ));
        for transient in [
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            reqwest::StatusCode::BAD_GATEWAY,
            reqwest::StatusCode::SERVICE_UNAVAILABLE,
        ] {
            assert!(matches!(
                classify_account_menu_status(transient),
                Some(WebRemixProfileCheck::TransientError)
            ));
        }
    }

    #[test]
    fn normalize_avatar_url_allows_only_https_google_yt_cdn_hosts() {
        assert_eq!(
            normalize_avatar_url("  //yt3.ggpht.com/a.jpg  ").as_deref(),
            Some("https://yt3.ggpht.com/a.jpg")
        );
        assert_eq!(
            normalize_avatar_url("https://lh3.googleusercontent.com/b=s96-c").as_deref(),
            Some("https://lh3.googleusercontent.com/b=s96-c")
        );
        assert_eq!(
            normalize_avatar_url("https://i.ytimg.com/vi/abc/hqdefault.jpg").as_deref(),
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg")
        );

        for rejected in [
            "",
            "   ",
            "data:image/svg+xml,<svg/>",
            "http://yt3.ggpht.com/a.jpg",
            "https://evilgoogleusercontent.com/a.jpg",
            "https://googleusercontent.com.evil.com/a.jpg",
            "https://example.com/a.jpg",
            "https://user:pass@yt3.ggpht.com/a.jpg",
            "https://yt3.ggpht.com:8443/a.jpg",
        ] {
            assert_eq!(
                normalize_avatar_url(rejected),
                None,
                "expected rejection for {rejected}"
            );
        }
    }
}
