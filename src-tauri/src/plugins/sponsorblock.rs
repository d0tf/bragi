use crate::config::{DoNotTrackConfig, SponsorBlockConfig};
use crate::models::SponsorSegment;
use crate::plugins::do_not_track::DoNotTrackGuard;
use reqwest::Client;
use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const MAX_SPONSORBLOCK_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_SPONSOR_SEGMENTS: usize = 128;
const MAX_SPONSOR_UUID_LEN: usize = 128;
const MAX_SPONSOR_CATEGORY_LEN: usize = 64;
const MAX_SPONSOR_TIMESTAMP_SECS: f64 = 86_400.0;
static SPONSORBLOCK_HTTP: OnceLock<Client> = OnceLock::new();

fn sponsorblock_http_client() -> &'static Client {
    SPONSORBLOCK_HTTP.get_or_init(|| {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(PublicIpDnsResolver))
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(10))
            .build()
            .expect("failed to build SponsorBlock HTTP client")
    })
}

#[derive(Debug, Deserialize)]
struct RawSkipSegment {
    segment: [f64; 2],
    #[serde(default)]
    category: String,
    #[serde(rename = "UUID", default)]
    uuid: String,
}

#[derive(Debug, Deserialize)]
struct HashPrefixVideoEntry {
    #[serde(rename = "videoID")]
    video_id: String,
    segments: Vec<RawSkipSegment>,
}

fn is_non_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_this_network = octets[0] == 0;
    let is_shared_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
    let is_benchmarking = octets[0] == 198 && (octets[1] & 0xfe) == 18;
    let is_reserved = octets[0] >= 240;

    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || is_this_network
        || is_shared_cgnat
        || is_benchmarking
        || is_reserved
}

pub(crate) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !is_non_public_ipv4(v4),
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            let seg0 = segs[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            let is_documentation = seg0 == 0x2001 && segs[1] == 0x0db8;
            let is_discard = seg0 == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0;
            let is_mapped_non_public = v6.to_ipv4_mapped().is_some_and(is_non_public_ipv4);
            let is_compat_non_public = v6.to_ipv4().is_some_and(is_non_public_ipv4);
            // NAT64 well-known prefix (64:ff9b::/96) and local-use (64:ff9b:1::/48)
            let is_nat64_non_public = if seg0 == 0x0064 && segs[1] == 0xff9b {
                if segs[2] == 1 {
                    true
                } else {
                    let embedded = Ipv4Addr::new(
                        (segs[6] >> 8) as u8,
                        segs[6] as u8,
                        (segs[7] >> 8) as u8,
                        segs[7] as u8,
                    );
                    is_non_public_ipv4(embedded)
                }
            } else {
                false
            };
            // 6to4 prefix (2002::/16) embedding an IPv4 address in segments[1..=2]
            let is_6to4_non_public = if seg0 == 0x2002 {
                let embedded = Ipv4Addr::new(
                    (segs[1] >> 8) as u8,
                    segs[1] as u8,
                    (segs[2] >> 8) as u8,
                    segs[2] as u8,
                );
                is_non_public_ipv4(embedded)
            } else {
                false
            };

            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local
                || is_link_local
                || is_documentation
                || is_discard
                || is_mapped_non_public
                || is_compat_non_public
                || is_nat64_non_public
                || is_6to4_non_public)
        }
    }
}

fn filter_public_socket_addrs(
    addrs: impl IntoIterator<Item = SocketAddr>,
) -> Result<Vec<SocketAddr>, std::io::Error> {
    let mut public = Vec::new();
    for addr in addrs {
        if !is_public_ip(addr.ip()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "blocked DNS resolution to non-public IP address",
            ));
        }
        public.push(addr);
    }
    if public.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "DNS resolution returned no addresses",
        ));
    }
    Ok(public)
}

/// Connect-time DNS resolver enforcing that every resolved socket IP is publicly routable
/// (prevents DNS-rebinding and private-DNS SSRF on outbound HTTP clients).
pub(crate) struct PublicIpDnsResolver;

impl reqwest::dns::Resolve for PublicIpDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let resolved = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let public = filter_public_socket_addrs(resolved)?;
            let addrs: reqwest::dns::Addrs = Box::new(public.into_iter());
            Ok(addrs)
        })
    }
}

pub(crate) fn is_public_url_host(host: Option<url::Host<&str>>) -> bool {
    match host {
        Some(url::Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            !lower.is_empty()
                && lower != "localhost"
                && !lower.ends_with(".localhost")
                && !lower.ends_with(".local")
                && !lower.ends_with(".internal")
        }
        Some(url::Host::Ipv4(ip)) => is_public_ip(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => is_public_ip(IpAddr::V6(ip)),
        None => false,
    }
}

pub fn validate_sponsorblock_url(raw: &str) -> Result<String, String> {
    let parsed =
        url::Url::parse(raw.trim()).map_err(|e| format!("Invalid SponsorBlock API URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("SponsorBlock API URL must use https".into());
    }
    if matches!(parsed.host_str(), None | Some("")) {
        return Err("SponsorBlock API URL must include a host".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("SponsorBlock API URL must not contain credentials".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("SponsorBlock API URL must not include query or fragment".into());
    }
    if !is_public_url_host(parsed.host()) {
        return Err("SponsorBlock API URL must point to a public host".into());
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

async fn fetch_json_bytes_bounded(
    client: &Client,
    url: &str,
    headers: reqwest::header::HeaderMap,
    query: &[(&str, &str)],
    max_bytes: usize,
) -> Option<Vec<u8>> {
    let mut resp = client
        .get(url)
        .headers(headers)
        .query(query)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return None;
    }

    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

/// Fetch skip segments for `video_id` from SponsorBlock API.
/// When Do-Not-Track hash-prefix mode is enabled, uses `/api/skipSegments/{sha256_prefix}`
/// so the full video ID is never sent to SponsorBlock in plaintext.
pub async fn fetch_segments(
    _http: &Client,
    video_id: &str,
    sb_cfg: &SponsorBlockConfig,
    dnt_cfg: &DoNotTrackConfig,
    dnt_guard: &DoNotTrackGuard,
) -> Vec<SponsorSegment> {
    if !sb_cfg.enabled || sb_cfg.categories.is_empty() || video_id.trim().is_empty() {
        return Vec::new();
    }

    let Ok(base) = validate_sponsorblock_url(&sb_cfg.api_url) else {
        return Vec::new();
    };
    let categories_json = serde_json::to_string(&sb_cfg.categories).unwrap_or_else(|_| "[]".into());
    let headers = dnt_guard.privacy_headers(dnt_cfg);
    let client = sponsorblock_http_client();

    let raw_segments: Vec<RawSkipSegment> =
        if dnt_cfg.enabled && dnt_cfg.use_sponsorblock_hash_prefix {
            let prefix = DoNotTrackGuard::sponsorblock_hash_prefix(video_id);
            let url = format!("{base}/api/skipSegments/{prefix}");
            match fetch_json_bytes_bounded(
                client,
                &url,
                headers,
                &[("categories", categories_json.as_str())],
                MAX_SPONSORBLOCK_RESPONSE_BYTES,
            )
            .await
            {
                Some(bytes) => match serde_json::from_slice::<Vec<HashPrefixVideoEntry>>(&bytes) {
                    Ok(entries) => entries
                        .into_iter()
                        .find(|e| e.video_id == video_id)
                        .map(|e| e.segments)
                        .unwrap_or_default(),
                    Err(_) => Vec::new(),
                },
                None => Vec::new(),
            }
        } else {
            let url = format!("{base}/api/skipSegments");
            match fetch_json_bytes_bounded(
                client,
                &url,
                headers,
                &[
                    ("videoID", video_id),
                    ("categories", categories_json.as_str()),
                ],
                MAX_SPONSORBLOCK_RESPONSE_BYTES,
            )
            .await
            {
                Some(bytes) => {
                    serde_json::from_slice::<Vec<RawSkipSegment>>(&bytes).unwrap_or_default()
                }
                None => Vec::new(),
            }
        };

    let parsed = sanitize_sponsor_segments(raw_segments);

    sort_and_merge_segments(parsed)
}

fn sanitize_sponsor_segments(raw_segments: Vec<RawSkipSegment>) -> Vec<SponsorSegment> {
    raw_segments
        .into_iter()
        .take(MAX_SPONSOR_SEGMENTS * 8)
        .filter_map(|s| {
            let [start, end] = s.segment;
            if !start.is_finite()
                || !end.is_finite()
                || start < 0.0
                || end <= start
                || end > MAX_SPONSOR_TIMESTAMP_SECS
            {
                return None;
            }
            if s.uuid.chars().any(char::is_control) || s.category.chars().any(char::is_control) {
                return None;
            }
            let uuid = s.uuid.trim();
            let category = s.category.trim();
            if uuid.len() > MAX_SPONSOR_UUID_LEN || category.len() > MAX_SPONSOR_CATEGORY_LEN {
                return None;
            }
            Some(SponsorSegment {
                uuid: uuid.to_string(),
                category: category.to_string(),
                start,
                end,
            })
        })
        .collect()
}

/// Sort segments by start time and merge overlapping intervals (ported from pear-desktop's segments.ts).
pub fn sort_and_merge_segments(mut segments: Vec<SponsorSegment>) -> Vec<SponsorSegment> {
    segments.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.end
                    .partial_cmp(&b.end)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    let mut compiled: Vec<SponsorSegment> = Vec::new();
    let mut current: Option<SponsorSegment> = None;

    for seg in segments {
        match &mut current {
            None => current = Some(seg),
            Some(cur) => {
                if cur.end < seg.start {
                    compiled.push(cur.clone());
                    *cur = seg;
                } else {
                    cur.end = cur.end.max(seg.end);
                }
            }
        }
    }

    if let Some(cur) = current {
        compiled.push(cur);
    }
    compiled.truncate(MAX_SPONSOR_SEGMENTS);

    compiled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64) -> SponsorSegment {
        SponsorSegment {
            uuid: format!("{start}-{end}"),
            category: "music_offtopic".into(),
            start,
            end,
        }
    }

    #[test]
    fn merges_overlapping_and_sorts_segments() {
        let input = vec![
            seg(10.0, 20.0),
            seg(0.0, 5.0),
            seg(15.0, 25.0),
            seg(3.0, 6.0),
        ];
        let merged = sort_and_merge_segments(input);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].start, 0.0);
        assert_eq!(merged[0].end, 6.0);
        assert_eq!(merged[1].start, 10.0);
        assert_eq!(merged[1].end, 25.0);
    }

    #[test]
    fn handles_empty_and_contained_segments() {
        assert!(sort_and_merge_segments(vec![]).is_empty());
        let merged = sort_and_merge_segments(vec![seg(1.0, 10.0), seg(2.0, 5.0)]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].start, 1.0);
        assert_eq!(merged[0].end, 10.0);
    }

    #[test]
    fn validate_sponsorblock_url_requires_https() {
        assert_eq!(
            validate_sponsorblock_url("https://sponsor.ajay.app").unwrap(),
            "https://sponsor.ajay.app"
        );
        assert_eq!(
            validate_sponsorblock_url("https://sponsor.ajay.app/").unwrap(),
            "https://sponsor.ajay.app"
        );

        assert!(validate_sponsorblock_url("http://sponsor.ajay.app").is_err());
        assert!(validate_sponsorblock_url("file:///etc/passwd").is_err());
        assert!(validate_sponsorblock_url("https://user:pass@example.com").is_err());
        assert!(validate_sponsorblock_url("").is_err());
    }

    #[test]
    fn rejects_query_fragment_and_private_hosts_in_sponsorblock_url() {
        assert_eq!(
            validate_sponsorblock_url("https://sponsor.ajay.app").unwrap(),
            "https://sponsor.ajay.app"
        );

        let rejected = [
            "https://sponsor.ajay.app?x=1",
            "https://sponsor.ajay.app#frag",
            "https://localhost:8443",
            "https://api.localhost",
            "https://nas.local",
            "https://service.internal",
            "https://127.0.0.1",
            "https://192.168.1.10",
            "https://10.0.0.1",
            "https://169.254.169.254",
            "https://100.64.0.1",
            "https://100.127.255.254",
            "https://0.1.2.3",
            "https://198.18.0.1",
            "https://240.0.0.1",
            "https://[::1]",
            "https://[fe80::1]",
            "https://[fd00::1]",
            "https://[::ffff:127.0.0.1]",
            "https://[::ffff:100.64.0.1]",
        ];
        for raw in rejected {
            assert!(
                validate_sponsorblock_url(raw).is_err(),
                "expected rejected SponsorBlock URL: {raw}"
            );
        }
    }

    #[tokio::test]
    async fn sponsorblock_client_does_not_follow_redirects_and_caps_response_size() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let target_hits = Arc::new(AtomicUsize::new(0));
        let target_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind target listener");
        let target_addr = target_listener.local_addr().expect("target addr");
        let target_hits_srv = Arc::clone(&target_hits);
        let target_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = target_listener.accept().await {
                target_hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
                    )
                    .await;
            }
        });

        let redirect_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind redirect listener");
        let redirect_addr = redirect_listener.local_addr().expect("redirect addr");
        let redirect_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = redirect_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/secret\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("build no-redirect test client");

        let redirect_url = format!("http://{redirect_addr}/api/skipSegments");
        let redirect_res = fetch_json_bytes_bounded(
            &client,
            &redirect_url,
            reqwest::header::HeaderMap::new(),
            &[],
            1024,
        )
        .await;
        assert!(redirect_res.is_none());
        assert_eq!(target_hits.load(Ordering::SeqCst), 0);

        let oversized_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind oversized listener");
        let oversized_addr = oversized_listener.local_addr().expect("oversized addr");
        let oversized_task = tokio::spawn(async move {
            if let Ok((mut socket, _)) = oversized_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let body = vec![b'a'; 128];
                let header = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(header).await;
                let _ = socket.write_all(&body).await;
            }
        });

        let oversized_url = format!("http://{oversized_addr}/api/skipSegments");
        let oversized_res = fetch_json_bytes_bounded(
            &client,
            &oversized_url,
            reqwest::header::HeaderMap::new(),
            &[],
            64,
        )
        .await;
        assert!(oversized_res.is_none());

        target_task.abort();
        let _ = redirect_task.await;
        let _ = oversized_task.await;
    }

    #[test]
    fn public_ip_and_dns_filter_reject_private_ipv6_transition_and_mixed_answers() {
        assert!(is_public_ip("1.1.1.1".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));

        for blocked in [
            "64:ff9b::127.0.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b:1::1.1.1.1",
            "2002:c0a8:0101::1",
            "2001:db8::1",
            "100::1",
        ] {
            let ip: IpAddr = blocked.parse().expect("valid IP literal");
            assert!(
                !is_public_ip(ip),
                "expected non-public IP rejection: {blocked}"
            );
        }

        let public_only = vec![
            "1.1.1.1:443".parse::<SocketAddr>().unwrap(),
            "[2606:4700:4700::1111]:443".parse::<SocketAddr>().unwrap(),
        ];
        assert_eq!(filter_public_socket_addrs(public_only).unwrap().len(), 2);

        assert!(filter_public_socket_addrs(Vec::<SocketAddr>::new()).is_err());

        let mixed = vec![
            "1.1.1.1:443".parse::<SocketAddr>().unwrap(),
            "127.0.0.1:443".parse::<SocketAddr>().unwrap(),
        ];
        assert!(filter_public_socket_addrs(mixed).is_err());
    }

    #[test]
    fn sanitizes_and_caps_sponsorblock_segments() {
        let invalid = vec![
            RawSkipSegment {
                segment: [-5.0, 10.0],
                category: "sponsor".into(),
                uuid: "neg-start".into(),
            },
            RawSkipSegment {
                segment: [f64::NAN, 10.0],
                category: "sponsor".into(),
                uuid: "nan-start".into(),
            },
            RawSkipSegment {
                segment: [1.0, f64::INFINITY],
                category: "sponsor".into(),
                uuid: "inf-end".into(),
            },
            RawSkipSegment {
                segment: [10.0, 10.0],
                category: "sponsor".into(),
                uuid: "equal".into(),
            },
            RawSkipSegment {
                segment: [12.0, 5.0],
                category: "sponsor".into(),
                uuid: "inverted".into(),
            },
            RawSkipSegment {
                segment: [10.0, 86_400.1],
                category: "sponsor".into(),
                uuid: "too-long".into(),
            },
            RawSkipSegment {
                segment: [1.0, 2.0],
                category: "sponsor".into(),
                uuid: "u".repeat(MAX_SPONSOR_UUID_LEN + 1),
            },
            RawSkipSegment {
                segment: [1.0, 2.0],
                category: "c".repeat(MAX_SPONSOR_CATEGORY_LEN + 1),
                uuid: "oversized-cat".into(),
            },
            RawSkipSegment {
                segment: [1.0, 2.0],
                category: "sponsor\n".into(),
                uuid: "ctrl-cat".into(),
            },
            RawSkipSegment {
                segment: [1.0, 2.0],
                category: "sponsor".into(),
                uuid: "ctrl\x07uuid".into(),
            },
            RawSkipSegment {
                segment: [10.0, 20.0],
                category: " music_offtopic ".into(),
                uuid: " valid-id ".into(),
            },
        ];

        let sanitized = sanitize_sponsor_segments(invalid);
        assert_eq!(sanitized.len(), 1);
        assert_eq!(sanitized[0].uuid, "valid-id");
        assert_eq!(sanitized[0].category, "music_offtopic");
        assert_eq!(sanitized[0].start, 10.0);
        assert_eq!(sanitized[0].end, 20.0);

        // 300 disjoint valid segments get capped at MAX_SPONSOR_SEGMENTS (128)
        let many: Vec<RawSkipSegment> = (0..300)
            .map(|i| {
                let start = (i * 10) as f64;
                RawSkipSegment {
                    segment: [start, start + 5.0],
                    category: "sponsor".into(),
                    uuid: format!("seg-{i}"),
                }
            })
            .collect();
        let merged = sort_and_merge_segments(sanitize_sponsor_segments(many));
        assert_eq!(merged.len(), MAX_SPONSOR_SEGMENTS);
        assert_eq!(merged[0].start, 0.0);
        assert_eq!(merged[0].end, 5.0);
    }
}
