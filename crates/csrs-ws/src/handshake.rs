// SPDX-License-Identifier: GPL-3.0-or-later
//! The opening handshake (RFC 6455 section 4) as the engine's listener answers it (`net_websocket.c:117-206`):
//! - `GET /ws` with a valid upgrade request: `101 Switching Protocols` with `Sec-WebSocket-Accept`;
//! - `GET /healthz`: `200 OK` (the deployment's health check);
//! - any other plain request: `404 Not Found`; an upgrade to another path is refused (libwebsockets drops it).
//!
//! The listener trusts `X-Forwarded-For` only from a loopback peer (its local reverse proxy); the request's value is
//! returned here and the host decides.

use crate::{base64, sha1::sha1};

/// The fixed GUID of RFC 6455 section 1.3.
pub const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Largest request header the host reads before refusing.
pub const MAX_REQUEST: usize = 16 * 1024;

/// `Sec-WebSocket-Accept` for a client's `Sec-WebSocket-Key`.
pub fn accept_key(key: &str) -> String {
    base64::encode(&sha1(format!("{}{GUID}", key.trim()).as_bytes()))
}

/// A parsed HTTP request head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// Header names lowercased, values trimmed, in order.
    pub headers: Vec<(String, String)>,
}

impl Request {
    /// Parses the head up to and including the blank line; `None` if it is not HTTP/1.1-shaped.
    pub fn parse(head: &[u8]) -> Option<Request> {
        let text = std::str::from_utf8(head).ok()?;
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, path, version) = (first.next()?, first.next()?, first.next()?);
        if !version.starts_with("HTTP/1.") {
            return None;
        }
        let headers = lines.take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned())).collect();
        Some(Request { method: method.to_owned(), path: path.to_owned(), headers })
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn has_token(&self, name: &str, token: &str) -> bool {
        self.header(name).is_some_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case(token)))
    }
}

/// What the server answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Upgrade: the bytes to send, then frames; `forwarded_for` is the request's `X-Forwarded-For`, if any.
    Upgrade { response: Vec<u8>, forwarded_for: Option<String> },
    /// A plain HTTP answer, after which the connection closes.
    Http { response: Vec<u8> },
    /// Close without answering (an upgrade the listener refuses).
    Refuse,
}

/// The listener's answer to a request head.
pub fn answer(head: &[u8]) -> Answer {
    let Some(req) = Request::parse(head) else { return Answer::Refuse };
    let upgrade = req.has_token("upgrade", "websocket");
    if !upgrade {
        let status = if req.method == "GET" && req.path == "/healthz" { "200 OK" } else { "404 Not Found" };
        return Answer::Http { response: format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").into_bytes() };
    }
    let key_ok = req.header("sec-websocket-key").and_then(base64::decode).is_some_and(|k| k.len() == 16);
    if req.method != "GET" || req.path != "/ws" || !req.has_token("connection", "upgrade") || req.header("sec-websocket-version") != Some("13") || !key_ok {
        return Answer::Refuse;
    }
    let key = req.header("sec-websocket-key").unwrap_or_default();
    // libwebsockets picks its only protocol, `csjs`, when the client names it; the browser client names none.
    let proto = if req.has_token("sec-websocket-protocol", "csjs") { "sec-websocket-protocol: csjs\r\n" } else { "" };
    let response = format!("HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\n{proto}\r\n", accept_key(key)).into_bytes();
    Answer::Upgrade { response, forwarded_for: req.header("x-forwarded-for").map(str::to_owned) }
}

/// A client's upgrade request for `path` on `host`, with a 16-byte nonce.
pub fn client_request(host: &str, path: &str, nonce: [u8; 16]) -> (Vec<u8>, String) {
    let key = base64::encode(&nonce);
    let req = format!("GET {path} HTTP/1.1\r\nhost: {host}\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-key: {key}\r\nsec-websocket-version: 13\r\n\r\n");
    (req.into_bytes(), key)
}

/// Whether a server's response head accepts the upgrade for `key`.
pub fn client_accepts(head: &[u8], key: &str) -> bool {
    let Ok(text) = std::str::from_utf8(head) else { return false };
    let status_ok = text.lines().next().is_some_and(|l| l.split(' ').nth(1) == Some("101"));
    let accept = text.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("sec-websocket-accept")).map(|(_, v)| v.trim());
    status_ok && accept == Some(accept_key(key).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_6455_accept_example() {
        assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn listener_answers() {
        let (req, key) = client_request("server:27016", "/ws", [7; 16]);
        let Answer::Upgrade { response, forwarded_for } = answer(&req) else { panic!("no upgrade") };
        assert!(client_accepts(&response, &key));
        assert_eq!(forwarded_for, None);
        let (other, _) = client_request("server:27016", "/other", [7; 16]);
        assert_eq!(answer(&other), Answer::Refuse);
        let Answer::Http { response } = answer(b"GET /healthz HTTP/1.1\r\nhost: x\r\n\r\n") else { panic!() };
        assert!(response.starts_with(b"HTTP/1.1 200 OK"));
        let Answer::Http { response } = answer(b"GET / HTTP/1.1\r\n\r\n") else { panic!() };
        assert!(response.starts_with(b"HTTP/1.1 404"));
        let xff = b"GET /ws HTTP/1.1\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nX-Forwarded-For: 192.0.2.4\r\n\r\n";
        let Answer::Upgrade { forwarded_for, .. } = answer(xff) else { panic!() };
        assert_eq!(forwarded_for.as_deref(), Some("192.0.2.4"));
        let bad_version = b"GET /ws HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n";
        assert_eq!(answer(bad_version), Answer::Refuse);
    }
}
