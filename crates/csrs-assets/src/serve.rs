// SPDX-License-Identifier: GPL-3.0-or-later
//! `serve`: a small local HTTP/1.1 server for a staged asset tree (`stage`
//! output). It replaces R2 and the CDN on one machine (decision D8): the same
//! keys and the same headers as `docs/a0-hosting.md` section 1, plus CORS, and
//! one log line per response so a test can add up the bytes a visit transferred.
//!
//! Only the three key shapes the manifest format defines are served:
//! `a/<xx>/<sha256>` (with `xx` the first two hex digits of the hash),
//! `m/<build-id>.json` and `m/latest.json`. Everything else is 404, so no path
//! from a request ever reaches the filesystem unchecked.
//!
//! Standard library only: one thread per connection, keep-alive, GET, HEAD
//! and OPTIONS (CORS preflight).

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The headers a key gets: `Content-Type` and `Cache-Control`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `a/<xx>/<sha256>`: immutable object bytes, never transformed.
    Object,
    /// `m/<build-id>.json`: an immutable manifest.
    Manifest,
    /// `m/latest.json`: the short-lived pointer.
    Pointer,
}

impl Kind {
    pub fn content_type(self) -> &'static str {
        match self {
            Kind::Object => "application/octet-stream",
            Kind::Manifest | Kind::Pointer => "application/json",
        }
    }

    pub fn cache_control(self) -> &'static str {
        match self {
            Kind::Object => "public, max-age=31536000, immutable, no-transform",
            Kind::Manifest => "public, max-age=31536000, immutable",
            Kind::Pointer => "public, max-age=60",
        }
    }
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Maps a request path (`/a/..`, `/m/..`, an optional `?query` already
/// removed) to a key and its kind, or `None` for anything else.
pub fn key(path: &str) -> Option<(String, Kind)> {
    let rest = path.strip_prefix('/')?;
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        ["a", xx, hash] if is_hex(hash, 64) && hash.starts_with(xx) && xx.len() == 2 => {
            Some((rest.to_string(), Kind::Object))
        }
        ["m", "latest.json"] => Some((rest.to_string(), Kind::Pointer)),
        ["m", name] => {
            let id = name.strip_suffix(".json")?;
            let ok = !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric());
            ok.then(|| (rest.to_string(), Kind::Manifest))
        }
        _ => None,
    }
}

/// One parsed request: method, path without query, and whether the client
/// wants the connection kept open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub keep_alive: bool,
}

/// Reads one request head. `Ok(None)` means the peer closed the connection
/// cleanly between requests. Bodies are not supported (GET/HEAD/OPTIONS only).
pub fn read_request(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut words = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (words.next(), words.next(), words.next()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request line"));
    };
    let mut keep_alive = version == "HTTP/1.1";
    let mut total = line.len();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "end of stream inside headers"));
        }
        total += header.len();
        if total > 16 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "request head too large"));
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.trim().eq_ignore_ascii_case("connection") {
                let value = value.trim().to_ascii_lowercase();
                if value.contains("close") {
                    keep_alive = false;
                } else if value.contains("keep-alive") {
                    keep_alive = true;
                }
            }
        }
    }
    let path = target.split(['?', '#']).next().unwrap_or("").to_string();
    Ok(Some(Request { method: method.to_string(), path, keep_alive }))
}

/// Settings shared by every connection.
#[derive(Debug, Clone)]
pub struct Config {
    pub root: PathBuf,
    /// Another staged tree whose `a/` objects are served when `root` lacks one (`serve --objects`, S4 task 9): a
    /// profile stage holds its own `m/` and only the objects the reference stage does not, and shares the rest.
    /// Manifests (`m/`) come from `root` only.
    pub objects: Option<PathBuf>,
    /// The `Access-Control-Allow-Origin` value: one origin, or `*`.
    pub allow_origin: String,
}

/// What one response did, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub status: u16,
    /// Body bytes written (0 for HEAD, OPTIONS and errors).
    pub body_bytes: u64,
}

fn head(out: &mut impl Write, status: u16, reason: &str, config: &Config, extra: &[(&str, String)], keep_alive: bool) -> io::Result<()> {
    let mut text = format!("HTTP/1.1 {status} {reason}\r\n");
    text.push_str(&format!("Access-Control-Allow-Origin: {}\r\n", config.allow_origin));
    if config.allow_origin != "*" {
        text.push_str("Vary: Origin\r\n");
    }
    for (name, value) in extra {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str(if keep_alive { "Connection: keep-alive\r\n" } else { "Connection: close\r\n" });
    text.push_str("\r\n");
    out.write_all(text.as_bytes())
}

/// Answers one request on `out`. Errors are only I/O errors on `out`.
pub fn respond(out: &mut impl Write, request: &Request, config: &Config) -> io::Result<Outcome> {
    let keep = request.keep_alive;
    let empty = |status| Outcome { status, body_bytes: 0 };
    match request.method.as_str() {
        "OPTIONS" => {
            let extra = [
                ("Access-Control-Allow-Methods", "GET, HEAD".to_string()),
                ("Access-Control-Max-Age", "86400".to_string()),
                ("Content-Length", "0".to_string()),
            ];
            head(out, 204, "No Content", config, &extra, keep)?;
            return Ok(empty(204));
        }
        "GET" | "HEAD" => {}
        _ => {
            let extra = [("Allow", "GET, HEAD, OPTIONS".to_string()), ("Content-Length", "0".to_string())];
            head(out, 405, "Method Not Allowed", config, &extra, keep)?;
            return Ok(empty(405));
        }
    }
    let not_found = |out: &mut dyn Write| -> io::Result<Outcome> {
        let mut out = out;
        head(&mut out, 404, "Not Found", config, &[("Content-Length", "0".to_string())], keep)?;
        Ok(empty(404))
    };
    let Some((key, kind)) = key(&request.path) else { return not_found(out) };
    let file = config.root.join(&key);
    let file = match (&config.objects, kind) {
        (Some(shared), Kind::Object) if !file.is_file() => shared.join(&key),
        _ => file,
    };
    let Ok(mut f) = File::open(&file) else { return not_found(out) };
    let Ok(meta) = f.metadata() else { return not_found(out) };
    if !meta.is_file() {
        return not_found(out);
    }
    let length = meta.len();
    let extra = [
        ("Content-Type", kind.content_type().to_string()),
        ("Cache-Control", kind.cache_control().to_string()),
        ("Content-Length", length.to_string()),
    ];
    head(out, 200, "OK", config, &extra, keep)?;
    if request.method == "HEAD" {
        return Ok(empty(200));
    }
    let sent = io::copy(&mut (&mut f).take(length), out)?;
    if sent != length {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, format!("{key}: file shrank while sending")));
    }
    Ok(Outcome { status: 200, body_bytes: sent })
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// Serves one connection until the peer closes it, asks to close, or idles 30 s.
/// Each response is logged as TSV: `unix_ms method path status body_bytes peer`.
fn connection(stream: TcpStream, config: &Config, log: &Mutex<Box<dyn Write + Send>>) {
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(write_half) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    let mut writer = io::BufWriter::with_capacity(256 * 1024, write_half);
    loop {
        let request = match read_request(&mut reader) {
            Ok(Some(r)) => r,
            _ => return,
        };
        let result = respond(&mut writer, &request, config).and_then(|o| writer.flush().map(|_| o));
        let (status, bytes) = match &result {
            Ok(o) => (o.status.to_string(), o.body_bytes),
            Err(_) => ("aborted".to_string(), 0),
        };
        if let Ok(mut log) = log.lock() {
            let _ = writeln!(log, "{}\t{}\t{}\t{}\t{}\t{}", now_ms(), request.method, request.path, status, bytes, peer);
            let _ = log.flush();
        }
        if result.is_err() || !request.keep_alive {
            return;
        }
    }
}

/// Listens on `listen` (for example `127.0.0.1:8081`) until the process ends.
pub fn serve(config: Config, listen: &str, log: Box<dyn Write + Send>) -> Result<(), String> {
    if !config.root.join("m/latest.json").is_file() {
        return Err(format!("{}: no m/latest.json; run `stage` first", config.root.display()));
    }
    let listener = TcpListener::bind(listen).map_err(|e| format!("{listen}: {e}"))?;
    let config = Arc::new(config);
    let log = Arc::new(Mutex::new(log));
    eprintln!(
        "serving {} on http://{} (Access-Control-Allow-Origin: {})",
        config.root.display(),
        listener.local_addr().map(|a| a.to_string()).unwrap_or_else(|_| listen.to_string()),
        config.allow_origin
    );
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let (config, log) = (Arc::clone(&config), Arc::clone(&log));
        std::thread::spawn(move || connection(stream, &config, &log));
    }
    Ok(())
}

/// Checks an `--origin` value: `*` or `scheme://host[:port]` without a path.
pub fn check_origin(origin: &str) -> Result<(), String> {
    if origin == "*" {
        return Ok(());
    }
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .ok_or_else(|| format!("--origin {origin:?}: expected * or http(s)://host[:port]"))?;
    if rest.is_empty() || rest.contains(['/', ' ', '\r', '\n']) {
        return Err(format!("--origin {origin:?}: expected * or http(s)://host[:port], no path"));
    }
    Ok(())
}

/// Used by `main`: the stage root must exist.
pub fn root(path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    p.canonicalize().map_err(|e| format!("{path}: {e}"))
}
