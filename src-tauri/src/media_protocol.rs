use crate::state::SharedAppState;
use crate::ytm;
use tauri::Manager;

fn parse_byte_range(header: Option<&str>, total_len: u64) -> (u64, u64) {
    const MAX_CHUNK: u64 = 2_097_152; // 2 MiB per HTTP range slice (fewer upstream round-trips)
    let has_total = total_len > 0;
    let last_byte = total_len.saturating_sub(1);
    let default_end = if has_total {
        (MAX_CHUNK - 1).min(last_byte)
    } else {
        MAX_CHUNK - 1
    };

    let Some(raw) = header.and_then(|s| s.trim().strip_prefix("bytes=")) else {
        return (0, default_end);
    };
    let first_range = raw.split(',').next().unwrap_or("").trim();
    let Some((start_str, end_str)) = first_range.split_once('-') else {
        return (0, default_end);
    };
    let parsed_start = start_str.trim().parse::<u64>().unwrap_or(0);
    let start = if has_total {
        parsed_start.min(last_byte)
    } else {
        parsed_start
    };
    let requested_end = end_str
        .trim()
        .parse::<u64>()
        .ok()
        .unwrap_or_else(|| start.saturating_add(MAX_CHUNK - 1));
    let mut capped_end = requested_end.min(start.saturating_add(MAX_CHUNK - 1));
    if has_total {
        capped_end = capped_end.min(last_byte);
    }
    (start, capped_end.max(start))
}

fn empty_media_response(status: u16) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .body(Vec::new())
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

fn validate_media_protocol_request(
    webview_label: &str,
    method: &tauri::http::Method,
) -> Result<(), u16> {
    if webview_label != "main" {
        return Err(403);
    }
    if method != tauri::http::Method::GET {
        return Err(405);
    }
    Ok(())
}

async fn read_media_response_body(
    upstream: &mut reqwest::Response,
    upstream_status: u16,
    max_chunk_len: usize,
) -> Result<Vec<u8>, &'static str> {
    if upstream_status == 206
        && upstream
            .content_length()
            .is_some_and(|len| len > max_chunk_len as u64)
    {
        return Err("upstream 206 body exceeded requested chunk length");
    }

    let initial_cap = upstream
        .content_length()
        .map(|len| (len as usize).min(max_chunk_len))
        .unwrap_or_else(|| max_chunk_len.min(64 * 1024));
    let mut buf = Vec::with_capacity(initial_cap);

    if upstream_status == 200 {
        while buf.len() < max_chunk_len {
            match upstream.chunk().await {
                Ok(Some(chunk)) => {
                    let remaining = max_chunk_len - buf.len();
                    let take = chunk.len().min(remaining);
                    buf.extend_from_slice(&chunk[..take]);
                }
                Ok(None) => break,
                Err(_) => return Err("upstream 200 read failed"),
            }
        }
        Ok(buf)
    } else {
        loop {
            match upstream.chunk().await {
                Ok(Some(chunk)) => {
                    if buf.len().saturating_add(chunk.len()) > max_chunk_len {
                        return Err("upstream 206 body exceeded requested chunk length");
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => return Err("upstream 206 read failed"),
            }
        }
        Ok(buf)
    }
}

pub(crate) fn handle_bragi_media_protocol<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    if let Err(status) = validate_media_protocol_request(ctx.webview_label(), request.method()) {
        responder.respond(empty_media_response(status));
        return;
    }
    let app = ctx.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        const MAX_FULL_200_BODY: u64 = 32 * 1024 * 1024;
        let path = request.uri().path();
        let key = path
            .trim_start_matches("/video/")
            .trim_start_matches('/')
            .to_string();

        let Some(state) = app.try_state::<SharedAppState>() else {
            responder.respond(empty_media_response(503));
            return;
        };

        if !ytm::is_valid_youtube_id(&key) {
            responder.respond(empty_media_response(400));
            return;
        }

        let Some(stream) = state.get_ambient_video(&key) else {
            responder.respond(empty_media_response(404));
            return;
        };

        let range_hdr = request
            .headers()
            .get("range")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let (start, end) = parse_byte_range(range_hdr.as_deref(), stream.content_length);

        let mut req = state
            .http
            .get(&stream.url)
            .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .timeout(std::time::Duration::from_secs(10));
        if let Some(ref ua) = stream.user_agent {
            req = req.header(reqwest::header::USER_AGENT, ua.as_str());
        }

        match req.send().await {
            Ok(mut upstream) => {
                let upstream_status = upstream.status().as_u16();
                if upstream_status == 403 || upstream_status == 410 {
                    state.remove_ambient_video(&key);
                }
                let allowed = upstream_status == 206 || (start == 0 && upstream_status == 200);
                if !allowed {
                    responder.respond(empty_media_response(502));
                    return;
                }
                if upstream_status == 200
                    && upstream
                        .content_length()
                        .is_some_and(|len| len > MAX_FULL_200_BODY)
                {
                    responder.respond(empty_media_response(502));
                    return;
                }

                let upstream_content_len = upstream.content_length();
                let upstream_cr = if upstream_status == 206 {
                    upstream
                        .headers()
                        .get(reqwest::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string)
                } else {
                    None
                };

                let max_chunk_len = (end.saturating_sub(start).saturating_add(1)) as usize;
                let body_res =
                    read_media_response_body(&mut upstream, upstream_status, max_chunk_len).await;

                match body_res {
                    Ok(bytes) => {
                        let len = bytes.len();
                        let actual_end = start.saturating_add(len.saturating_sub(1) as u64);
                        let total_len = if stream.content_length > 0 {
                            stream.content_length
                        } else if upstream_status == 200 {
                            upstream_content_len.unwrap_or(0)
                        } else {
                            0
                        };
                        let content_range = upstream_cr.unwrap_or_else(|| {
                            if total_len > 0 {
                                format!("bytes {start}-{actual_end}/{total_len}")
                            } else {
                                format!("bytes {start}-{actual_end}/*")
                            }
                        });
                        let resp = tauri::http::Response::builder()
                            .status(206)
                            .header("Content-Type", stream.mime_type.as_str())
                            .header("Accept-Ranges", "bytes")
                            .header("Cache-Control", "private, max-age=300")
                            .header("Content-Range", content_range)
                            .header("Content-Length", len.to_string())
                            .body(bytes)
                            .unwrap_or_else(|_| empty_media_response(502));
                        responder.respond(resp);
                    }
                    Err(_) => {
                        responder.respond(empty_media_response(502));
                    }
                }
            }
            Err(_) => {
                responder.respond(empty_media_response(502));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        empty_media_response, parse_byte_range, read_media_response_body,
        validate_media_protocol_request,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parse_byte_range_respects_open_ranges_and_unknown_total_length() {
        assert_eq!(
            parse_byte_range(Some("bytes=0-"), 10_000_000),
            (0, 2_097_151)
        );
        assert_eq!(
            parse_byte_range(Some("bytes=1048576-2097151"), 10_000_000),
            (1_048_576, 2_097_151)
        );
        assert_eq!(
            parse_byte_range(Some("bytes=3000000-3004095"), 10_000_000),
            (3_000_000, 3_004_095)
        );
        assert_eq!(
            parse_byte_range(Some("bytes=9500000-"), 10_000_000),
            (9_500_000, 9_999_999)
        );
        // When content_length is 0 (unknown), seeking to an arbitrary start offset must still be preserved
        assert_eq!(
            parse_byte_range(Some("bytes=4500000-"), 0),
            (4_500_000, 6_597_151)
        );
        assert_eq!(parse_byte_range(None, 10_000_000), (0, 2_097_151));
        assert_eq!(parse_byte_range(None, 0), (0, 2_097_151));
    }

    #[test]
    fn empty_media_response_builds_without_panicking() {
        let not_found = empty_media_response(404);
        assert_eq!(not_found.status().as_u16(), 404);
        assert!(not_found.body().is_empty());

        let bad_gateway = empty_media_response(502);
        assert_eq!(bad_gateway.status().as_u16(), 502);
        assert!(bad_gateway.body().is_empty());
    }

    #[tokio::test]
    async fn read_media_response_body_accepts_bounded_206_and_rejects_oversized_206() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let addr = listener.local_addr().expect("local addr");

        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 1024];
                    let n = socket.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");

                    if first_line.contains("/chunked") {
                        let header = "HTTP/1.1 206 Partial Content\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                        let chunk = vec![0xCDu8; 64];
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(b"40\r\n").await;
                        let _ = socket.write_all(&chunk).await;
                        let _ = socket.write_all(b"\r\n40\r\n").await;
                        let _ = socket.write_all(&chunk).await;
                        let _ = socket.write_all(b"\r\n0\r\n\r\n").await;
                    } else {
                        let body = vec![0xABu8; 128];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-127/256\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&body).await;
                    }
                    let _ = socket.shutdown().await;
                });
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build reqwest client");

        // 1. Content-Length 128 within 128-byte cap -> Ok
        let mut resp = client
            .get(format!("http://{addr}/with-cl"))
            .send()
            .await
            .expect("send /with-cl");
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.content_length(), Some(128));
        let body = read_media_response_body(&mut resp, 206, 128)
            .await
            .expect("bounded 206 with Content-Length should succeed");
        assert_eq!(body, vec![0xABu8; 128]);

        // 2. Content-Length 128 exceeding 64-byte cap -> Err (fast-fail)
        let mut resp = client
            .get(format!("http://{addr}/with-cl"))
            .send()
            .await
            .expect("send /with-cl oversized");
        assert_eq!(resp.status().as_u16(), 206);
        let err = read_media_response_body(&mut resp, 206, 64)
            .await
            .expect_err("oversized 206 with Content-Length should fail");
        assert!(err.contains("exceeded"), "unexpected error: {err}");

        // 3. Chunked (unknown length) 128 bytes within 128-byte cap -> Ok
        let mut resp = client
            .get(format!("http://{addr}/chunked"))
            .send()
            .await
            .expect("send /chunked");
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.content_length(), None);
        let body = read_media_response_body(&mut resp, 206, 128)
            .await
            .expect("bounded chunked 206 should succeed");
        assert_eq!(body, vec![0xCDu8; 128]);

        // 4. Chunked (unknown length) 128 bytes exceeding 64-byte cap -> Err (streaming check)
        let mut resp = client
            .get(format!("http://{addr}/chunked"))
            .send()
            .await
            .expect("send /chunked oversized");
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.content_length(), None);
        let err = read_media_response_body(&mut resp, 206, 64)
            .await
            .expect_err("oversized chunked 206 should fail");
        assert!(err.contains("exceeded"), "unexpected error: {err}");

        server.abort();
    }

    #[test]
    fn validate_media_protocol_request_allows_only_main_webview_get() {
        use tauri::http::Method;

        assert_eq!(
            validate_media_protocol_request("main", &Method::GET),
            Ok(())
        );
        assert_eq!(
            validate_media_protocol_request("ytm-login", &Method::GET),
            Err(403)
        );
        assert_eq!(
            validate_media_protocol_request("other", &Method::GET),
            Err(403)
        );
        assert_eq!(
            validate_media_protocol_request("main", &Method::POST),
            Err(405)
        );
        assert_eq!(
            validate_media_protocol_request("main", &Method::HEAD),
            Err(405)
        );
        assert_eq!(
            validate_media_protocol_request("main", &Method::OPTIONS),
            Err(405)
        );
    }
}
