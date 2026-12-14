use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use symphonia::core::io::MediaSource;

const CHUNK_SIZE: u64 = 1024 * 1024; // 1 MiB bounded Range chunks (avoids googlevideo throttle)
const MAX_WINDOW_BYTES: usize = 24 * 1024 * 1024;

struct StreamBuf {
    data: Vec<u8>,
    start: u64,
    read_pos: u64,
    total_len: Option<u64>,
    eof: bool,
    err: Option<String>,
    generation: u64,
}

impl StreamBuf {
    fn end(&self) -> u64 {
        self.start + self.data.len() as u64
    }
}

struct SharedState {
    buf: Mutex<StreamBuf>,
    cond: Condvar,
    kill: AtomicBool,
}

/// Symphonia `MediaSource` backed by bounded HTTP Range fetches on a dedicated worker thread.
pub struct HttpMediaSource {
    state: Arc<SharedState>,
    worker: Option<std::thread::JoinHandle<()>>,
}

static SHARED_HTTP_CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();

fn blocking_http_client() -> Result<&'static reqwest::blocking::Client, String> {
    if let Some(c) = SHARED_HTTP_CLIENT.get() {
        return Ok(c);
    }
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let _ = SHARED_HTTP_CLIENT.set(client);
    SHARED_HTTP_CLIENT
        .get()
        .ok_or_else(|| "http client init failed".to_string())
}

impl HttpMediaSource {
    pub fn open(url: &str, headers: &HashMap<String, String>) -> Result<Self, String> {
        let client = blocking_http_client()?.clone();

        let state = Arc::new(SharedState {
            buf: Mutex::new(StreamBuf {
                data: Vec::with_capacity(CHUNK_SIZE as usize),
                start: 0,
                read_pos: 0,
                total_len: None,
                eof: false,
                err: None,
                generation: 0,
            }),
            cond: Condvar::new(),
            kill: AtomicBool::new(false),
        });

        let state_bg = Arc::clone(&state);
        let url_owned = url.to_string();
        let headers_owned = headers.clone();

        let worker = std::thread::Builder::new()
            .name("betterytm-http-range".into())
            .spawn(move || {
                fetch_loop(client, &url_owned, &headers_owned, state_bg);
            })
            .map_err(|e| format!("spawn fetch thread: {e}"))?;

        // Wait for initial probe chunk or error
        {
            let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
            while guard.data.is_empty() && !guard.eof && guard.err.is_none() {
                guard = state.cond.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            if let Some(err) = guard.err.clone() {
                state.kill.store(true, Ordering::Release);
                return Err(err);
            }
        }

        Ok(Self {
            state,
            worker: Some(worker),
        })
    }
}

impl Drop for HttpMediaSource {
    fn drop(&mut self) {
        self.state.kill.store(true, Ordering::Release);
        self.state.cond.notify_all();
        // Detach worker instead of blocking mixer_thread up to 20s on stalled network reads.
        drop(self.worker.take());
    }
}

fn fetch_loop(
    client: reqwest::blocking::Client,
    url: &str,
    headers: &HashMap<String, String>,
    state: Arc<SharedState>,
) {
    let mut cursor: u64 = 0;
    let mut active_gen: u64 = 0;

    while !state.kill.load(Ordering::Acquire) {
        let total_known = {
            let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
            if guard.generation != active_gen {
                active_gen = guard.generation;
                cursor = guard.start + guard.data.len() as u64;
            }
            if let Some(tot) = guard.total_len {
                if cursor >= tot {
                    guard.eof = true;
                    state.cond.notify_all();
                    while !state.kill.load(Ordering::Acquire) && guard.generation == active_gen {
                        guard = state.cond.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                    if state.kill.load(Ordering::Acquire) {
                        break;
                    }
                    active_gen = guard.generation;
                    cursor = guard.start + guard.data.len() as u64;
                    continue;
                }
            }
            // Backpressure if buffer far ahead of reader
            while !state.kill.load(Ordering::Acquire)
                && guard.generation == active_gen
                && guard.end().saturating_sub(guard.read_pos) >= MAX_WINDOW_BYTES as u64
            {
                guard = state.cond.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            if state.kill.load(Ordering::Acquire) {
                break;
            }
            if guard.generation != active_gen {
                active_gen = guard.generation;
                cursor = guard.start + guard.data.len() as u64;
                continue;
            }
            guard.total_len
        };

        let end = match total_known {
            Some(tot) => (cursor + CHUNK_SIZE - 1).min(tot.saturating_sub(1)),
            None => cursor + CHUNK_SIZE - 1,
        };
        let range_header = format!("bytes={cursor}-{end}");
        let mut req = client.get(url).header("Range", range_header);
        for (k, v) in headers {
            req = req.header(k, v);
        }

        match req.send() {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
                    if status.as_u16() == 416 {
                        guard.eof = true;
                    } else {
                        guard.err = Some(format!("HTTP {status} fetching media range"));
                    }
                    state.cond.notify_all();
                    break;
                }
                let parsed_total = parse_content_range_total(
                    resp.headers()
                        .get("content-range")
                        .and_then(|v| v.to_str().ok()),
                )
                .or_else(|| {
                    if status.as_u16() == 200 {
                        resp.content_length()
                    } else {
                        None
                    }
                });
                let bytes = match resp.bytes() {
                    Ok(b) => b,
                    Err(e) => {
                        let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
                        guard.err = Some(format!("read range bytes: {e}"));
                        state.cond.notify_all();
                        break;
                    }
                };
                if bytes.is_empty() {
                    let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
                    guard.eof = true;
                    state.cond.notify_all();
                    break;
                }

                if status.as_u16() == 200 && cursor > 0 {
                    let full_len = bytes.len() as u64;
                    let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.generation != active_gen {
                        continue;
                    }
                    guard.total_len = Some(full_len);
                    if full_len > cursor {
                        guard.data.extend_from_slice(&bytes[cursor as usize..]);
                        cursor = full_len;
                    }
                    guard.eof = true;
                    state.cond.notify_all();
                    continue;
                }

                let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
                if guard.generation != active_gen {
                    continue;
                }
                if let Some(tot) = parsed_total {
                    guard.total_len = Some(tot);
                }
                guard.data.extend_from_slice(&bytes);
                cursor += bytes.len() as u64;
                if status.as_u16() == 200 || (bytes.len() as u64) < CHUNK_SIZE {
                    if guard.total_len.is_none() {
                        guard.total_len = Some(cursor);
                    }
                    guard.eof = true;
                }
                // Trim already-consumed prefix beyond 4 MiB lookback
                let keep_from = guard.read_pos.saturating_sub(4 * 1024 * 1024);
                if keep_from > guard.start {
                    let drop_n = (keep_from - guard.start) as usize;
                    if drop_n < guard.data.len() {
                        guard.data.drain(..drop_n);
                        guard.start += drop_n as u64;
                    }
                }
                state.cond.notify_all();
            }
            Err(e) => {
                let mut guard = state.buf.lock().unwrap_or_else(|e| e.into_inner());
                guard.err = Some(format!("network error: {e}"));
                state.cond.notify_all();
                break;
            }
        }
    }
}

fn parse_content_range_total(header: Option<&str>) -> Option<u64> {
    let h = header?;
    let (_, total_part) = h.split_once('/')?;
    if total_part.trim() == "*" {
        return None;
    }
    total_part.trim().parse::<u64>().ok()
}

impl Read for HttpMediaSource {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        let mut guard = self.state.buf.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(err) = &guard.err {
                return Err(std::io::Error::other(err.clone()));
            }
            if guard.read_pos >= guard.start && guard.read_pos < guard.end() {
                let offset = (guard.read_pos - guard.start) as usize;
                let avail = &guard.data[offset..];
                let n = avail.len().min(dst.len());
                dst[..n].copy_from_slice(&avail[..n]);
                guard.read_pos += n as u64;
                self.state.cond.notify_all();
                return Ok(n);
            }
            if guard.eof {
                if let Some(tot) = guard.total_len {
                    if guard.read_pos >= tot {
                        return Ok(0);
                    }
                } else {
                    return Ok(0);
                }
            }
            if self.state.kill.load(Ordering::Acquire) {
                return Ok(0);
            }
            guard = self
                .state
                .cond
                .wait(guard)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Seek for HttpMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let mut guard = self.state.buf.lock().unwrap_or_else(|e| e.into_inner());
        let new_pos: i64 = match pos {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => guard.read_pos as i64 + d,
            SeekFrom::End(d) => {
                let tot = guard.total_len.ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::Unsupported, "unknown length")
                })?;
                tot as i64 + d
            }
        };
        if new_pos < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "negative seek",
            ));
        }
        let target = new_pos as u64;
        guard.read_pos = target;
        if target < guard.start || target > guard.end() {
            guard.data.clear();
            guard.start = target;
            guard.eof = false;
            guard.generation += 1;
            self.state.cond.notify_all();
        }
        Ok(target)
    }
}

impl MediaSource for HttpMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.state
            .buf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .total_len
    }
}
