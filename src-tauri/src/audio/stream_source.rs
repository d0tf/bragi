use reqwest::header::{ACCEPT_ENCODING, RANGE, USER_AGENT};
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;
use symphonia::core::io::MediaSource;
use tokio::task::JoinHandle;

const CHUNK_SIZE: u64 = 256 * 1024; // 256 KB (~14.5s OPUS 140k) for snappy startup & seeking
const MAX_CACHED_CHUNKS: usize = 32; // ~8 MB max per active track for lean memory footprint
const PREFETCH_AHEAD_CHUNKS: u64 = 2; // Keep next ~512 KB (~29s OPUS) prefetched ahead in RAM

/// Seekable HTTP Range-buffered MediaSource for Symphonia with single-flight background prefetching.
/// Streams audio chunks asynchronously ahead of the read head so playback stays smooth even when
/// YouTube's CDN paces individual range requests below 150 KB/s.
pub struct HttpRangeMediaSource {
    url: String,
    user_agent: Option<String>,
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
    total_len: u64,
    pos: u64,
    supports_ranges: bool,
    chunks: HashMap<u64, Vec<u8>>,
    chunk_order: Vec<u64>,
    in_flight: HashMap<u64, JoinHandle<io::Result<Vec<u8>>>>,
}

impl HttpRangeMediaSource {
    pub fn open(
        url: String,
        content_length_hint: u64,
        user_agent: Option<String>,
        http: reqwest::Client,
        runtime: tokio::runtime::Handle,
    ) -> io::Result<Self> {
        let mut total_len = content_length_hint;

        // Fetch first chunk (0..CHUNK_SIZE-1) to prime metadata/headers and discover exact total length
        let first_end = if total_len > 0 {
            (CHUNK_SIZE - 1).min(total_len - 1)
        } else {
            CHUNK_SIZE - 1
        };

        let (first_bytes, discovered_len, first_status) = runtime.block_on(
            fetch_range_with_retry(http.clone(), url.clone(), user_agent.clone(), 0, first_end),
        )?;

        if let Some(len) = discovered_len {
            total_len = len;
        } else if total_len == 0 {
            total_len = first_bytes.len() as u64;
        }

        let mut chunks = HashMap::new();
        chunks.insert(0, first_bytes);

        let mut source = Self {
            url,
            user_agent,
            http,
            runtime,
            total_len,
            pos: 0,
            supports_ranges: first_status == 206,
            chunks,
            chunk_order: vec![0],
            in_flight: HashMap::new(),
        };
        source.schedule_prefetch(0);
        Ok(source)
    }

    fn insert_chunk(&mut self, chunk_idx: u64, bytes: Vec<u8>, protected_start: u64) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.chunks.entry(chunk_idx) {
            e.insert(bytes);
            return;
        }
        let protected_end = protected_start.saturating_add(PREFETCH_AHEAD_CHUNKS);
        while self.chunk_order.len() >= MAX_CACHED_CHUNKS {
            // Keep chunk 0 (container headers / moov atom) and the active read-ahead window
            let evict_pos = self
                .chunk_order
                .iter()
                .position(|&idx| idx != 0 && (idx < protected_start || idx > protected_end))
                .or_else(|| self.chunk_order.iter().position(|&idx| idx != 0));
            if let Some(pos) = evict_pos {
                let evicted = self.chunk_order.remove(pos);
                self.chunks.remove(&evicted);
            } else {
                break;
            }
        }
        self.chunks.insert(chunk_idx, bytes);
        self.chunk_order.push(chunk_idx);
    }

    fn reap_finished_prefetches(&mut self, active_chunk: u64) {
        let finished_keys: Vec<u64> = self
            .in_flight
            .iter()
            .filter_map(|(&idx, handle)| handle.is_finished().then_some(idx))
            .collect();
        for idx in finished_keys {
            if let Some(handle) = self.in_flight.remove(&idx)
                && let Ok(Ok(bytes)) = self.runtime.block_on(handle)
            {
                self.insert_chunk(idx, bytes, active_chunk);
            }
        }
    }

    fn cancel_stale_prefetches(&mut self, active_chunk: u64) {
        let max_keep = active_chunk.saturating_add(PREFETCH_AHEAD_CHUNKS);
        let stale_keys: Vec<u64> = self
            .in_flight
            .keys()
            .copied()
            .filter(|&idx| idx < active_chunk || idx > max_keep)
            .collect();
        for idx in stale_keys {
            if let Some(handle) = self.in_flight.remove(&idx) {
                handle.abort();
            }
        }
    }

    fn schedule_prefetch(&mut self, from_chunk: u64) {
        if !self.supports_ranges || self.total_len <= CHUNK_SIZE {
            return;
        }
        self.reap_finished_prefetches(from_chunk);
        self.cancel_stale_prefetches(from_chunk);

        let max_chunk = self.total_len.saturating_sub(1) / CHUNK_SIZE;
        let last_target = from_chunk
            .saturating_add(PREFETCH_AHEAD_CHUNKS)
            .min(max_chunk);
        for target in from_chunk.saturating_add(1)..=last_target {
            if self.chunks.contains_key(&target) || self.in_flight.contains_key(&target) {
                continue;
            }
            let start = target * CHUNK_SIZE;
            if start >= self.total_len {
                break;
            }
            let end = (start + CHUNK_SIZE - 1).min(self.total_len.saturating_sub(1));
            let http = self.http.clone();
            let url = self.url.clone();
            let ua = self.user_agent.clone();
            let handle = self.runtime.spawn(async move {
                fetch_range_async(&http, &url, ua.as_deref(), start, end)
                    .await
                    .map(|(bytes, _, _)| bytes)
            });
            self.in_flight.insert(target, handle);
        }
    }

    fn ensure_chunk(&mut self, chunk_idx: u64) -> io::Result<&[u8]> {
        let start = chunk_idx * CHUNK_SIZE;
        if start >= self.total_len {
            return Ok(&[]);
        }

        self.reap_finished_prefetches(chunk_idx);

        if self.chunks.contains_key(&chunk_idx) {
            self.schedule_prefetch(chunk_idx);
            return Ok(self
                .chunks
                .get(&chunk_idx)
                .map(|v| v.as_slice())
                .unwrap_or(&[]));
        }

        if let Some(handle) = self.in_flight.remove(&chunk_idx) {
            match self.runtime.block_on(handle) {
                Ok(Ok(bytes)) => {
                    self.insert_chunk(chunk_idx, bytes, chunk_idx);
                    self.schedule_prefetch(chunk_idx);
                    return Ok(self
                        .chunks
                        .get(&chunk_idx)
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]));
                }
                Ok(Err(e)) if !is_retryable_range_error(&e) => {
                    return Err(e);
                }
                Ok(Err(_)) | Err(_) => {
                    // Transient speculative prefetch failure: fall through to one fresh synchronous fetch.
                }
            }
        }

        self.cancel_stale_prefetches(chunk_idx);
        let end = (start + CHUNK_SIZE - 1).min(self.total_len.saturating_sub(1));
        let (bytes, _, _) = self.runtime.block_on(fetch_range_with_retry(
            self.http.clone(),
            self.url.clone(),
            self.user_agent.clone(),
            start,
            end,
        ))?;

        self.insert_chunk(chunk_idx, bytes, chunk_idx);
        self.schedule_prefetch(chunk_idx);

        Ok(self
            .chunks
            .get(&chunk_idx)
            .map(|v| v.as_slice())
            .unwrap_or(&[]))
    }
}

impl Drop for HttpRangeMediaSource {
    fn drop(&mut self) {
        for (_, handle) in self.in_flight.drain() {
            handle.abort();
        }
    }
}

fn validate_range_status(status: u16, start: u64) -> io::Result<()> {
    if status == 206 || (start == 0 && status == 200) {
        return Ok(());
    }
    if start > 0 && status == 200 {
        return Err(io::Error::other(format!(
            "Upstream ignored Range header at offset {start} (HTTP {status})"
        )));
    }
    if status == 403 || status == 410 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Audio stream URL expired or rejected (HTTP {status} at offset {start})"),
        ));
    }
    Err(io::Error::other(format!(
        "HTTP status {status} for audio range at offset {start}"
    )))
}

fn is_retryable_range_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return false;
    }
    let msg = err.to_string();
    !(msg.contains("ignored Range header")
        || msg.contains("exceeded requested range length")
        || msg.contains("HTTP status 4"))
}

async fn fetch_range_with_retry(
    http: reqwest::Client,
    url: String,
    user_agent: Option<String>,
    start: u64,
    end: u64,
) -> io::Result<(Vec<u8>, Option<u64>, u16)> {
    match fetch_range_async(&http, &url, user_agent.as_deref(), start, end).await {
        Ok(ok) => Ok(ok),
        Err(err) if is_retryable_range_error(&err) => {
            tokio::time::sleep(Duration::from_millis(150)).await;
            fetch_range_async(&http, &url, user_agent.as_deref(), start, end).await
        }
        Err(err) => Err(err),
    }
}

async fn fetch_range_async(
    client: &reqwest::Client,
    url: &str,
    user_agent: Option<&str>,
    start: u64,
    end: u64,
) -> io::Result<(Vec<u8>, Option<u64>, u16)> {
    let range_header = format!("bytes={start}-{end}");
    let mut req = client
        .get(url)
        .header(RANGE, range_header)
        .header(ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(12));
    if let Some(ua_val) = user_agent {
        req = req.header(USER_AGENT, ua_val);
    }
    let mut resp = req
        .send()
        .await
        .map_err(|e| io::Error::other(format!("HTTP range error: {e}")))?;

    let status = resp.status().as_u16();
    validate_range_status(status, start)?;

    let total_from_header = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.rsplit('/').next())
        .and_then(|n| n.parse::<u64>().ok())
        .or_else(|| {
            if status == 200 {
                resp.content_length()
            } else {
                None
            }
        });

    let expected_len = (end.saturating_sub(start).saturating_add(1)) as usize;
    let data = if status == 200 {
        let mut buf = Vec::with_capacity(expected_len.min(CHUNK_SIZE as usize));
        while buf.len() < expected_len {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let remaining = expected_len - buf.len();
                    let take = chunk.len().min(remaining);
                    buf.extend_from_slice(&chunk[..take]);
                }
                Ok(None) => break,
                Err(e) => {
                    return Err(io::Error::other(format!("HTTP body error: {e}")));
                }
            }
        }
        buf
    } else {
        if resp
            .content_length()
            .is_some_and(|len| len > expected_len as u64)
        {
            return Err(io::Error::other(format!(
                "HTTP 206 body exceeded requested range length ({expected_len} bytes)"
            )));
        }
        let initial_cap = resp
            .content_length()
            .map(|len| (len as usize).min(expected_len))
            .unwrap_or_else(|| expected_len.min(64 * 1024));
        let mut buf = Vec::with_capacity(initial_cap);
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| io::Error::other(format!("HTTP body error: {e}")))?
        {
            if buf.len().saturating_add(chunk.len()) > expected_len {
                return Err(io::Error::other(format!(
                    "HTTP 206 body exceeded requested range length ({expected_len} bytes)"
                )));
            }
            buf.extend_from_slice(&chunk);
        }
        buf
    };

    Ok((data, total_from_header, status))
}

impl Read for HttpRangeMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.total_len || buf.is_empty() {
            return Ok(0);
        }

        let chunk_idx = self.pos / CHUNK_SIZE;
        let offset = (self.pos % CHUNK_SIZE) as usize;
        let data = self.ensure_chunk(chunk_idx)?;
        if offset >= data.len() {
            return Ok(0);
        }

        let available = data.len() - offset;
        let to_copy = available.min(buf.len());
        buf[..to_copy].copy_from_slice(&data[offset..offset + to_copy]);
        self.pos += to_copy as u64;
        Ok(to_copy)
    }
}

impl Seek for HttpRangeMediaSource {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let new_pos: i64 = match style {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::End(delta) => self.total_len as i64 + delta,
            SeekFrom::Current(delta) => self.pos as i64 + delta,
        };
        if new_pos < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start of stream",
            ));
        }
        self.pos = (new_pos as u64).min(self.total_len);
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeMediaSource {
    fn is_seekable(&self) -> bool {
        self.total_len > 0
    }

    fn byte_len(&self) -> Option<u64> {
        if self.total_len > 0 {
            Some(self.total_len)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("build tokio test runtime")
    }

    fn loopback_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build reqwest client")
    }

    fn synthetic_buffer(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| {
                ((i.wrapping_mul(31) ^ (i >> 8).wrapping_mul(17) ^ (i >> 16).wrapping_mul(7))
                    & 0xFF) as u8
            })
            .collect()
    }

    fn spawn_range_server(rt: &tokio::runtime::Runtime, data: Arc<Vec<u8>>) -> SocketAddr {
        rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind loopback listener");
            let addr = listener.local_addr().expect("local addr");

            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let data = Arc::clone(&data);
                    tokio::spawn(async move {
                        let mut req_buf = Vec::with_capacity(1024);
                        let mut chunk = [0u8; 512];
                        loop {
                            let n = match socket.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => n,
                            };
                            req_buf.extend_from_slice(&chunk[..n]);
                            if req_buf.windows(4).any(|w| w == b"\r\n\r\n") || req_buf.len() > 8192
                            {
                                break;
                            }
                        }

                        let req_str = String::from_utf8_lossy(&req_buf);
                        let mut range_bounds: Option<(usize, usize)> = None;
                        for line in req_str.lines() {
                            if let Some((name, value)) = line.split_once(':')
                                && name.trim().eq_ignore_ascii_case("range")
                                    && let Some(spec) = value.trim().strip_prefix("bytes=")
                                        && let Some((s, e)) = spec.split_once('-')
                                            && let (Ok(start), Ok(end)) =
                                                (s.parse::<usize>(), e.parse::<usize>())
                                            {
                                                range_bounds = Some((start, end));
                                            }
                        }

                        let total = data.len();
                        let (start, end) = range_bounds.unwrap_or((0, total.saturating_sub(1)));
                        let clamped_end = end.min(total.saturating_sub(1));
                        if start >= total || start > clamped_end {
                            let resp = format!(
                                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                            let _ = socket.write_all(resp.as_bytes()).await;
                            let _ = socket.shutdown().await;
                            return;
                        }

                        let slice = &data[start..=clamped_end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{clamped_end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            slice.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(slice).await;
                        let _ = socket.shutdown().await;
                    });
                }
            });

            addr
        })
    }

    fn spawn_status_server(rt: &tokio::runtime::Runtime, status_line: &'static str) -> SocketAddr {
        rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind loopback listener");
            let addr = listener.local_addr().expect("local addr");

            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    tokio::spawn(async move {
                        let mut buf = [0u8; 512];
                        let _ = socket.read(&mut buf).await;
                        let resp = format!(
                            "HTTP/1.1 {status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                        let _ = socket.shutdown().await;
                    });
                }
            });

            addr
        })
    }

    #[test]
    fn opens_reads_across_chunk_boundary_and_seeks() {
        let rt = test_runtime();
        let total = 1_200_000usize; // ~1.2 MB spanning 3 chunks of 512 KB
        let expected = Arc::new(synthetic_buffer(total));
        let addr = spawn_range_server(&rt, Arc::clone(&expected));
        let url = format!("http://{addr}/audio.webm");

        let mut source =
            HttpRangeMediaSource::open(url, 0, None, loopback_client(), rt.handle().clone())
                .expect("open range source");

        assert!(source.is_seekable());
        assert_eq!(source.byte_len(), Some(total as u64));

        // Read across the 512 KB chunk boundary (chunk 0 -> chunk 1).
        let boundary_start = (CHUNK_SIZE - 32) as usize;
        assert_eq!(
            source.seek(SeekFrom::Start(boundary_start as u64)).unwrap(),
            boundary_start as u64
        );
        let mut cross = [0u8; 64];
        source.read_exact(&mut cross).unwrap();
        assert_eq!(&cross[..], &expected[boundary_start..boundary_start + 64]);

        // SeekFrom::Start into chunk 1.
        assert_eq!(source.seek(SeekFrom::Start(600_000)).unwrap(), 600_000);
        let mut mid = [0u8; 32];
        source.read_exact(&mut mid).unwrap();
        assert_eq!(&mid[..], &expected[600_000..600_032]);

        // SeekFrom::End into chunk 2.
        assert_eq!(
            source.seek(SeekFrom::End(-16)).unwrap(),
            (total - 16) as u64
        );
        let mut tail = [0u8; 16];
        source.read_exact(&mut tail).unwrap();
        assert_eq!(&tail[..], &expected[total - 16..total]);

        // SeekFrom::Current backwards from EOF.
        assert_eq!(
            source.seek(SeekFrom::Current(-4)).unwrap(),
            (total - 4) as u64
        );
        let mut last4 = [0u8; 4];
        source.read_exact(&mut last4).unwrap();
        assert_eq!(&last4[..], &expected[total - 4..total]);
    }

    #[test]
    fn rejects_negative_seek() {
        let rt = test_runtime();
        let expected = Arc::new(synthetic_buffer(4096));
        let addr = spawn_range_server(&rt, expected);
        let url = format!("http://{addr}/audio.webm");

        let mut source =
            HttpRangeMediaSource::open(url, 4096, None, loopback_client(), rt.handle().clone())
                .expect("open range source");

        let err = source.seek(SeekFrom::Current(-1)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn handles_http_error_status() {
        let rt = test_runtime();
        let addr = spawn_status_server(&rt, "403 Forbidden");
        let url = format!("http://{addr}/forbidden.webm");

        let res = HttpRangeMediaSource::open(url, 0, None, loopback_client(), rt.handle().clone());
        assert!(res.is_err());
    }

    #[test]
    fn forwards_custom_user_agent_on_range_requests() {
        let rt = test_runtime();
        let seen_ua = Arc::new(std::sync::Mutex::new(String::new()));
        let seen_ua_srv = Arc::clone(&seen_ua);

        let addr = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    for line in req.lines() {
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("user-agent") {
                                *seen_ua_srv.lock().unwrap() = v.trim().to_string();
                            }
                    }
                    let body = b"OggS1234";
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-7/8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                    let _ = socket.shutdown().await;
                }
            });
            addr
        });

        let custom_ua = "BragiVisionTestUA/1.02";
        let url = format!("http://{addr}/audio.webm");
        let _source = HttpRangeMediaSource::open(
            url,
            8,
            Some(custom_ua.to_string()),
            loopback_client(),
            rt.handle().clone(),
        )
        .expect("open with custom UA");

        assert_eq!(seen_ua.lock().unwrap().as_str(), custom_ua);
    }

    #[test]
    fn rejects_http_200_when_nonzero_range_offset_requested() {
        assert!(validate_range_status(206, 524_288).is_ok());
        assert!(validate_range_status(200, 0).is_ok());
        let err = validate_range_status(200, 524_288).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Other);
        assert!(
            err.to_string().contains("524288"),
            "unexpected error message: {err}"
        );

        let err_403 = validate_range_status(403, 524_288).unwrap_err();
        assert_eq!(err_403.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            err_403.to_string().contains("HTTP 403")
                && !err_403.to_string().contains("ignored Range header"),
            "unexpected 403 error message: {err_403}"
        );

        let err_410 = validate_range_status(410, 0).unwrap_err();
        assert_eq!(err_410.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            err_410.to_string().contains("HTTP 410"),
            "unexpected 410 error message: {err_410}"
        );

        let err_503 = validate_range_status(503, 524_288).unwrap_err();
        assert_eq!(err_503.kind(), io::ErrorKind::Other);
        assert!(
            err_503.to_string().contains("HTTP status 503")
                && !err_503.to_string().contains("ignored Range header"),
            "unexpected 503 error message: {err_503}"
        );

        // End-to-end check: a server ignoring Range and always returning 200 OK
        // caps chunk 0 to CHUNK_SIZE and fails on chunk 1 instead of corrupting offsets.
        let rt = test_runtime();
        let total = (CHUNK_SIZE as usize) + 1024;
        let full_body = Arc::new(synthetic_buffer(total));
        let srv_body = Arc::clone(&full_body);
        let addr = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let body = Arc::clone(&srv_body);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let _ = socket.read(&mut buf).await;
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&body).await;
                        let _ = socket.shutdown().await;
                    });
                }
            });
            addr
        });

        let url = format!("http://{addr}/full-200.webm");
        let mut source =
            HttpRangeMediaSource::open(url, 0, None, loopback_client(), rt.handle().clone())
                .expect("chunk 0 should accept 200 OK");
        assert_eq!(source.byte_len(), Some(total as u64));
        assert_eq!(
            source.chunks.get(&0).map(|c| c.len()),
            Some(CHUNK_SIZE as usize)
        );

        source
            .seek(SeekFrom::Start(CHUNK_SIZE))
            .expect("seek to chunk 1");
        let mut buf = [0u8; 16];
        let err = source.read(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Other);
    }

    #[test]
    fn rejects_oversized_http_206_response_body() {
        let rt = test_runtime();
        let oversized_len = (CHUNK_SIZE as usize) + 4096;
        let payload = Arc::new(synthetic_buffer(oversized_len));

        // 1. Oversized 206 with Content-Length header (fast-fail path).
        let payload_cl = Arc::clone(&payload);
        let addr_cl = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_cl.len() - 1,
                        payload_cl.len(),
                        payload_cl.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&payload_cl).await;
                    let _ = socket.shutdown().await;
                }
            });
            addr
        });

        let err = match HttpRangeMediaSource::open(
            format!("http://{addr_cl}/oversized-cl.webm"),
            0,
            None,
            loopback_client(),
            rt.handle().clone(),
        ) {
            Ok(_) => panic!("expected oversized 206 with Content-Length to fail"),
            Err(err) => err,
        };
        assert!(
            err.to_string().contains("exceeded requested range length"),
            "unexpected error message (Content-Length): {err}"
        );

        // 2. Oversized 206 without Content-Length header (streaming chunk-cap path).
        let payload_stream = Arc::clone(&payload);
        let addr_stream = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let header = "HTTP/1.1 206 Partial Content\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&payload_stream).await;
                    let _ = socket.shutdown().await;
                }
            });
            addr
        });

        let err = match HttpRangeMediaSource::open(
            format!("http://{addr_stream}/oversized-stream.webm"),
            0,
            None,
            loopback_client(),
            rt.handle().clone(),
        ) {
            Ok(_) => panic!("expected oversized 206 without Content-Length to fail"),
            Err(err) => err,
        };
        assert!(
            err.to_string().contains("exceeded requested range length"),
            "unexpected error message (streaming): {err}"
        );
    }

    #[test]
    fn prefetches_next_chunks_in_background_for_zero_wait_boundary_reads() {
        let rt = test_runtime();
        let total = (CHUNK_SIZE as usize) * 3 + 4096;
        let expected = Arc::new(synthetic_buffer(total));
        let request_counts = Arc::new(std::sync::Mutex::new(HashMap::<usize, usize>::new()));
        let req_counts_srv = Arc::clone(&request_counts);
        let data_srv = Arc::clone(&expected);

        let addr = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let data = Arc::clone(&data_srv);
                    let counts = Arc::clone(&req_counts_srv);
                    tokio::spawn(async move {
                        let mut req_buf = Vec::with_capacity(1024);
                        let mut chunk = [0u8; 512];
                        loop {
                            let n = match socket.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => n,
                            };
                            req_buf.extend_from_slice(&chunk[..n]);
                            if req_buf.windows(4).any(|w| w == b"\r\n\r\n") || req_buf.len() > 8192
                            {
                                break;
                            }
                        }
                        let req_str = String::from_utf8_lossy(&req_buf);
                        let mut range_bounds: Option<(usize, usize)> = None;
                        for line in req_str.lines() {
                            if let Some((name, value)) = line.split_once(':')
                                && name.trim().eq_ignore_ascii_case("range")
                                && let Some(spec) = value.trim().strip_prefix("bytes=")
                                && let Some((s, e)) = spec.split_once('-')
                                && let (Ok(start), Ok(end)) =
                                    (s.parse::<usize>(), e.parse::<usize>())
                            {
                                range_bounds = Some((start, end));
                            }
                        }
                        let (start, end) = range_bounds.unwrap_or((0, data.len() - 1));
                        let clamped_end = end.min(data.len() - 1);
                        let chunk_idx = start / (CHUNK_SIZE as usize);
                        *counts.lock().unwrap().entry(chunk_idx).or_insert(0) += 1;
                        if chunk_idx > 0 {
                            tokio::time::sleep(Duration::from_millis(120)).await;
                        }
                        let slice = &data[start..=clamped_end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{clamped_end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            data.len(),
                            slice.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(slice).await;
                        let _ = socket.shutdown().await;
                    });
                }
            });
            addr
        });

        let url = format!("http://{addr}/prefetch.webm");
        let mut source =
            HttpRangeMediaSource::open(url, 0, None, loopback_client(), rt.handle().clone())
                .expect("open range source");

        // Allow background prefetches for chunk 1 and chunk 2 to complete while chunk 0 "plays"
        std::thread::sleep(Duration::from_millis(260));

        let t0 = std::time::Instant::now();
        source.seek(SeekFrom::Start(CHUNK_SIZE)).unwrap();
        let mut b1 = [0u8; 32];
        source.read_exact(&mut b1).unwrap();
        source.seek(SeekFrom::Start(CHUNK_SIZE * 2)).unwrap();
        let mut b2 = [0u8; 32];
        source.read_exact(&mut b2).unwrap();
        let elapsed = t0.elapsed();

        assert_eq!(
            &b1[..],
            &expected[CHUNK_SIZE as usize..CHUNK_SIZE as usize + 32]
        );
        assert_eq!(
            &b2[..],
            &expected[(CHUNK_SIZE * 2) as usize..(CHUNK_SIZE * 2) as usize + 32]
        );
        assert!(
            elapsed < Duration::from_millis(80),
            "prefetched chunk boundary reads should hit RAM with near-zero wait, got {elapsed:?}"
        );

        let counts = request_counts.lock().unwrap();
        assert_eq!(counts.get(&0), Some(&1));
        assert_eq!(counts.get(&1), Some(&1));
        assert_eq!(counts.get(&2), Some(&1));
    }

    #[test]
    fn drop_aborts_in_flight_prefetch_tasks_cleanly() {
        let rt = test_runtime();
        let total = (CHUNK_SIZE as usize) * 3;
        let payload = Arc::new(synthetic_buffer(CHUNK_SIZE as usize));
        let payload_srv = Arc::clone(&payload);

        let addr = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let body = Arc::clone(&payload_srv);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let n = socket.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        if req.contains("bytes=0-") {
                            let header = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len() - 1,
                                body.len()
                            );
                            let _ = socket.write_all(header.as_bytes()).await;
                            let _ = socket.write_all(&body).await;
                            let _ = socket.shutdown().await;
                        } else {
                            // Stall prefetch connections indefinitely
                            tokio::time::sleep(Duration::from_secs(30)).await;
                        }
                    });
                }
            });
            addr
        });

        let source = HttpRangeMediaSource::open(
            format!("http://{addr}/slow-prefetch.webm"),
            total as u64,
            None,
            loopback_client(),
            rt.handle().clone(),
        )
        .expect("open chunk 0");
        assert!(!source.in_flight.is_empty());

        let t0 = std::time::Instant::now();
        drop(source);
        assert!(
            t0.elapsed() < Duration::from_millis(50),
            "dropping source must abort in-flight prefetch handles immediately"
        );
    }

    #[test]
    fn preserves_permission_denied_fast_fail_from_in_flight_prefetch() {
        let rt = test_runtime();
        let total = (CHUNK_SIZE as usize) * 2;
        let payload = Arc::new(synthetic_buffer(CHUNK_SIZE as usize));
        let payload_srv = Arc::clone(&payload);

        let addr = rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let body = Arc::clone(&payload_srv);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let n = socket.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        if req.contains("bytes=0-") {
                            let header = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len() - 1,
                                body.len()
                            );
                            let _ = socket.write_all(header.as_bytes()).await;
                            let _ = socket.write_all(&body).await;
                        } else {
                            let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = socket.write_all(resp.as_bytes()).await;
                        }
                        let _ = socket.shutdown().await;
                    });
                }
            });
            addr
        });

        let mut source = HttpRangeMediaSource::open(
            format!("http://{addr}/expiring.webm"),
            total as u64,
            None,
            loopback_client(),
            rt.handle().clone(),
        )
        .expect("open chunk 0");

        source.seek(SeekFrom::Start(CHUNK_SIZE)).unwrap();
        let mut buf = [0u8; 16];
        let err = source.read(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("HTTP 403"));
    }
}
