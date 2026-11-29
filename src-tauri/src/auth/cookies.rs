use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use sha1::{Digest, Sha1};
use std::time::{SystemTime, UNIX_EPOCH};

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
pub const MAX_COOKIE_INPUT_BYTES: usize = 512 * 1024;
pub const YTM_WEB_ORIGIN: &str = "https://music.youtube.com";
pub const YTM_WEB_CLIENT_VERSION: &str = "1.20250401.01.00";
pub(crate) const YTM_WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36";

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
    headers.insert(
        REFERER,
        HeaderValue::from_static("https://music.youtube.com/"),
    );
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
    if raw.len() > MAX_COOKIE_INPUT_BYTES {
        return Err(
            "Cookie input is too large (max 512 KB). Export only music.youtube.com cookies and try again."
                .into(),
        );
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            "Please paste a YouTube Music cookie, cURL command, or import a cookies.txt file."
                .into(),
        );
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
            if domain == "youtube.com" || domain.ends_with(".youtube.com") {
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
                if let Some(escaped) = chars.next() {
                    out.push(escaped);
                }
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
                let value = raw[start..start + end_rel].trim().replace(['\r', '\n'], "");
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            extract_sapisid(&parsed_cmd).as_deref(),
            Some("win_sapi/123&x")
        );
        assert!(parsed_cmd.contains("SID=win_sid"));

        // Windows Chrome/Edge "Copy as PowerShell"
        let ps = r#"
$session = New-Object Microsoft.PowerShell.Commands.WebRequestSession
$session.Cookies.Add((New-Object System.Net.Cookie("SID", "ps_sid_val", "/", ".youtube.com")))
$session.Cookies.Add((New-Object System.Net.Cookie("SAPISID", "ps_sapi_777/abc", "/", ".youtube.com")))
Invoke-WebRequest -UseBasicParsing -Uri "https://music.youtube.com/youtubei/v1/browse" -WebSession $session
"#;
        let parsed_ps = parse_cookie_input(ps).expect("powershell");
        assert_eq!(
            extract_sapisid(&parsed_ps).as_deref(),
            Some("ps_sapi_777/abc")
        );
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
        assert_eq!(
            extract_sapisid(&parsed_fetch).as_deref(),
            Some("fetch_sapi_888")
        );
        assert!(parsed_fetch.contains("SID=fetch_sid"));
    }

    #[test]
    fn computes_rfc_sapisidhash_header() {
        let cookie = "SID=foo; SAPISID=test_sapisid_value";
        let header = build_sapisidhash_header(cookie, "https://music.youtube.com", 1_700_000_000)
            .expect("sapisidhash");
        assert!(header.starts_with("SAPISIDHASH 1700000000_"));
        let hex_part = header.split('_').nth(1).unwrap();
        assert_eq!(hex_part.len(), 40);
        assert!(hex_part.chars().all(|c| c.is_ascii_hexdigit()));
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
    fn rejects_lookalike_youtube_domains_and_oversized_cookie_input() {
        // Lookalike domains alone must not be accepted as YouTube cookies
        let lookalike_only = "\
# Netscape HTTP Cookie File
notyoutube.com\tTRUE\t/\tTRUE\t1999999999\tSAPISID\tevil_sapi_1
evilyoutube.com\tTRUE\t/\tTRUE\t1999999999\tSAPISID\tevil_sapi_2
";
        assert!(parse_cookie_input(lookalike_only).is_err());

        // Real .youtube.com row followed by a lookalike row must preserve only .youtube.com
        let mixed = "\
# Netscape HTTP Cookie File
.youtube.com\tTRUE\t/\tTRUE\t1999999999\tSAPISID\treal_sapi_value
notyoutube.com\tTRUE\t/\tTRUE\t1999999999\tSAPISID\tspoofed_sapi_value
";
        let parsed = parse_cookie_input(mixed).expect("mixed netscape cookies.txt");
        assert_eq!(extract_sapisid(&parsed).as_deref(), Some("real_sapi_value"));
        assert!(!parsed.contains("spoofed_sapi_value"));

        // Input exceeding MAX_COOKIE_INPUT_BYTES must be rejected early
        let oversized = format!(
            "SAPISID=abc; SID={}",
            "x".repeat(MAX_COOKIE_INPUT_BYTES + 1)
        );
        let err = parse_cookie_input(&oversized).expect_err("oversized input must fail");
        assert!(
            err.to_ascii_lowercase().contains("too large"),
            "unexpected oversized error: {err}"
        );
    }
}
