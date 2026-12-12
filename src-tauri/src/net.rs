use serde::de::DeserializeOwned;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

pub const MAX_SAFE_HTTP_REDIRECTS: usize = 5;
/// Maximum JSON payload accepted from YouTube InnerTube and Google Data API endpoints (8 MiB).
pub(crate) const MAX_INNERTUBE_JSON_BYTES: usize = 8 * 1024 * 1024;
const MAX_INITIAL_JSON_PREALLOC_BYTES: usize = 256 * 1024;

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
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

pub fn is_valid_https_public_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && is_public_url_host(parsed.host())
}

/// Redirect policy that permits legitimate public HTTPS CDN hops (such as
/// `googlevideo.com` 302 redirects) up to `MAX_SAFE_HTTP_REDIRECTS`, while
/// blocking HTTP downgrades, embedded credentials, and redirects to loopback
/// or private/link-local hosts.
pub fn build_safe_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_SAFE_HTTP_REDIRECTS {
            return attempt.error("too many HTTP redirects");
        }
        if !is_valid_https_public_url(attempt.url().as_str()) {
            return attempt.error("blocked redirect to disallowed host or scheme");
        }
        attempt.follow()
    })
}

/// Read raw bytes from a `reqwest::Response` while enforcing a strict byte ceiling
/// and bounded initial heap pre-allocation.
pub(crate) async fn read_bounded_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
    initial_cap_cap: usize,
) -> Result<Vec<u8>, String> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(format!("response exceeded {max_bytes} byte limit"));
    }

    let cap_limit = initial_cap_cap.max(1);
    let initial_cap = resp
        .content_length()
        .map(|len| {
            usize::try_from(len)
                .unwrap_or(cap_limit)
                .min(max_bytes)
                .min(cap_limit)
        })
        .unwrap_or_else(|| max_bytes.min(16 * 1024));
    let mut body = Vec::with_capacity(initial_cap);

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("response read error: {e}"))?
    {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeded {max_bytes} byte limit"));
        }
        body.extend_from_slice(&chunk);
    }

    Ok(body)
}

/// Read and deserialize JSON from a `reqwest::Response` while enforcing a strict byte ceiling.
/// Callers are expected to inspect HTTP status separately when non-2xx responses carry diagnostics.
pub(crate) async fn read_bounded_json<T: DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    let body = read_bounded_bytes(resp, max_bytes, MAX_INITIAL_JSON_PREALLOC_BYTES).await?;
    serde_json::from_slice::<T>(&body).map_err(|e| format!("JSON parse error: {e}"))
}

/// Check that the `reqwest::Response` has a 2xx success status, then read and deserialize
/// bounded JSON.
pub(crate) async fn read_bounded_json_checked<T: DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    read_bounded_json(resp, max_bytes).await
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn validates_https_public_urls_only() {
        assert!(is_valid_https_public_url(
            "https://rr1.googlevideo.com/videoplayback?id=1"
        ));
        assert!(is_valid_https_public_url("https://cdn.example/251"));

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
                !is_valid_https_public_url(raw),
                "expected rejected stream URL: {raw}"
            );
        }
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

    #[tokio::test]
    async fn read_bounded_json_accepts_valid_and_rejects_oversized_or_malformed() {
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
        let ok_val: serde_json::Value = read_bounded_json(ok_resp, 64)
            .await
            .expect("valid small JSON should succeed");
        assert_eq!(ok_val["ok"], true);

        let cl_resp = client
            .get(format!("http://{addr}/too-large-cl"))
            .send()
            .await
            .expect("send /too-large-cl");
        let cl_err = read_bounded_json::<serde_json::Value>(cl_resp, 64)
            .await
            .expect_err("oversized Content-Length should fail");
        assert!(cl_err.contains("exceeded"), "unexpected error: {cl_err}");

        let stream_resp = client
            .get(format!("http://{addr}/too-large-stream"))
            .send()
            .await
            .expect("send /too-large-stream");
        let stream_err = read_bounded_json::<serde_json::Value>(stream_resp, 64)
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
        let bad_err = read_bounded_json::<serde_json::Value>(bad_resp, 64)
            .await
            .expect_err("malformed JSON should fail");
        assert!(
            bad_err.contains("JSON parse error"),
            "unexpected error: {bad_err}"
        );

        server.abort();
    }

    #[tokio::test]
    async fn read_bounded_json_checked_rejects_oversized_and_non_2xx_payloads() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("local addr");

        let server = tokio::spawn(async move {
            for _ in 0..3 {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut req_buf = [0u8; 512];
                    let n = socket.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");

                    let resp = if first_line.contains("/ok") {
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}".to_string()
                    } else if first_line.contains("/err") {
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\":false}".to_string()
                    } else {
                        let big = format!("{{\"s\":\"{}\"}}", "x".repeat(120));
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{big}"
                        )
                    };
                    let _ = socket.write_all(resp.as_bytes()).await;
                }
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build loopback test client");

        let ok_resp = client
            .get(format!("http://{addr}/ok"))
            .send()
            .await
            .expect("send /ok");
        let parsed: serde_json::Value = read_bounded_json_checked(ok_resp, 64)
            .await
            .expect("valid json");
        assert_eq!(parsed["ok"], true);

        let err_resp = client
            .get(format!("http://{addr}/err"))
            .send()
            .await
            .expect("send /err");
        assert!(
            read_bounded_json_checked::<serde_json::Value>(err_resp, 64)
                .await
                .is_err()
        );

        let big_resp = client
            .get(format!("http://{addr}/big"))
            .send()
            .await
            .expect("send /big");
        assert!(
            read_bounded_json_checked::<serde_json::Value>(big_resp, 64)
                .await
                .is_err()
        );

        let _ = server.await;
    }
}
