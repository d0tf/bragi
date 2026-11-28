use reqwest::header::RANGE;
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};
use symphonia::core::io::MediaSource;

const CHUNK_SIZE: u64 = 512 * 1024; // 512 KB range chunks for fast startup & instant seeking
const MAX_CACHED_CHUNKS: usize = 48; // ~24 MB max per active track

/// Seekable HTTP Range-buffered MediaSource for Symphonia.
/// Streams audio chunks on demand using a Tokio runtime handle so playback starts
/// in <500ms and seeking jumps straight to the target byte range.
pub struct HttpRangeMediaSource {
    url: String,
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
    total_len: u64,
    pos: u64,
    chunks: HashMap<u64, Vec<u8>>,
    chunk_order: Vec<u64>,
}

impl HttpRangeMediaSource {
    pub fn open(
        url: String,
        content_length_hint: u64,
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

        let (first_bytes, discovered_len) =
            fetch_range(&http, &runtime, &url, 0, first_end)?;

        if let Some(len) = discovered_len {
            total_len = len;
        } else if total_len == 0 {
            total_len = first_bytes.len() as u64;
        }

        let mut chunks = HashMap::new();
        chunks.insert(0, first_bytes);

        Ok(Self {
            url,
            http,
            runtime,
            total_len,
            pos: 0,
            chunks,
            chunk_order: vec![0],
        })
    }

    fn ensure_chunk(&mut self, chunk_idx: u64) -> io::Result<&[u8]> {
        if !self.chunks.contains_key(&chunk_idx) {
            let start = chunk_idx * CHUNK_SIZE;
            if start >= self.total_len {
                return Ok(&[]);
            }
            let end = (start + CHUNK_SIZE - 1).min(self.total_len.saturating_sub(1));
            let (bytes, _) = fetch_range(&self.http, &self.runtime, &self.url, start, end)?;

            if self.chunk_order.len() >= MAX_CACHED_CHUNKS {
                // Keep chunk 0 (container headers / moov atom) and evict oldest non-zero chunk
                if let Some(evict_pos) = self.chunk_order.iter().position(|&idx| idx != 0) {
                    let evicted = self.chunk_order.remove(evict_pos);
                    self.chunks.remove(&evicted);
                }
            }
            self.chunks.insert(chunk_idx, bytes);
            self.chunk_order.push(chunk_idx);
        }

        Ok(self.chunks.get(&chunk_idx).map(|v| v.as_slice()).unwrap_or(&[]))
    }
}

fn fetch_range(
    http: &reqwest::Client,
    runtime: &tokio::runtime::Handle,
    url: &str,
    start: u64,
    end: u64,
) -> io::Result<(Vec<u8>, Option<u64>)> {
    let range_header = format!("bytes={start}-{end}");
    let url = url.to_string();
    let client = http.clone();

    runtime.block_on(async move {
        let resp = client
            .get(&url)
            .header(RANGE, range_header)
            .send()
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("HTTP range error: {e}")))?;

        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("HTTP status {} for audio range", resp.status()),
            ));
        }

        let total_from_header = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|n| n.parse::<u64>().ok())
            .or_else(|| {
                if resp.status().as_u16() == 200 {
                    resp.content_length()
                } else {
                    None
                }
            });

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("HTTP body error: {e}")))?;

        Ok((bytes.to_vec(), total_from_header))
    })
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
