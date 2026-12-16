// SPDX-License-Identifier: GPL-3.0-or-later
//! A passive, incremental WebSocket parser for one direction of a TCP connection.
//!
//! Written for `csrs-capture` (S3) and moved here in S4 so the host reads frames with the same code. The proxy forwards every byte unchanged and feeds a copy here, so parsing can never alter the
//! traffic. The parser sees the HTTP upgrade header, then RFC 6455 frames (section 5.2):
//! - byte 0: FIN (0x80), RSV1-3 (0x70), opcode (0x0f);
//! - byte 1: MASK (0x80) and a 7-bit length; 126 means a 16-bit length follows, 127 a 64-bit one
//!   (both big-endian);
//! - a 4-byte masking key if MASK is set, then the payload (XORed with the key, byte i with key[i % 4]).
//!
//! Data messages may be split into fragments (opcode 0 continues, FIN ends), and control frames
//! (close 8, ping 9, pong 10) may appear between fragments. The engine's listener reassembles
//! fragments the same way (`engine/common/net_websocket.c:163-169`) and negotiates no extension,
//! so RSV bits must be zero. Anything unexpected is reported once, and the rest of the stream is
//! passed on as raw bytes.

/// Which peer wrote the bytes: clients must mask every frame, servers must mask none (RFC 6455 5.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Client,
    Server,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// The HTTP header block, up to and including the blank line.
    Http(Vec<u8>),
    /// A complete binary message: for this server, one engine datagram.
    Binary(Vec<u8>),
    Text(Vec<u8>),
    /// Close, ping or pong.
    Control { opcode: u8, payload: Vec<u8> },
    /// A protocol violation; everything after it arrives as `Raw`.
    Error(String),
    /// Bytes not parsed: after an error, or after an HTTP exchange that was not an upgrade.
    Raw(Vec<u8>),
}

/// Messages above this are refused: the engine's own limit is `NET_MAX_FRAGMENT` (65535) per datagram.
pub const MAX_MESSAGE: u64 = 1 << 24;
const MAX_HTTP_HEADER: usize = 16 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Http,
    Frames,
    Raw,
}

pub struct Parser {
    side: Side,
    state: State,
    buf: Vec<u8>,
    /// The opcode and payload so far of a fragmented data message.
    partial: Option<(u8, Vec<u8>)>,
    /// The largest frame or message accepted.
    max: u64,
}

impl Parser {
    pub fn new(side: Side) -> Self {
        Self::with_max_message(side, MAX_MESSAGE)
    }

    /// A parser that refuses any frame or reassembled message above `max` bytes as soon as its length is known
    /// (the server uses the engine's datagram limit, so a peer cannot make it buffer more).
    pub fn with_max_message(side: Side, max: u64) -> Self {
        Parser { side, state: State::Http, buf: Vec::new(), partial: None, max }
    }

    /// Feeds the next bytes of the stream and appends the events they complete.
    pub fn push(&mut self, data: &[u8], out: &mut Vec<Event>) {
        if self.state == State::Raw {
            if !data.is_empty() {
                out.push(Event::Raw(data.to_vec()));
            }
            return;
        }
        self.buf.extend_from_slice(data);
        loop {
            let progressed = match self.state {
                State::Http => self.http(out),
                State::Frames => self.frame(out),
                State::Raw => {
                    if !self.buf.is_empty() {
                        out.push(Event::Raw(std::mem::take(&mut self.buf)));
                    }
                    false
                }
            };
            if !progressed {
                return;
            }
        }
    }

    fn fail(&mut self, why: String, out: &mut Vec<Event>) -> bool {
        out.push(Event::Error(why));
        self.state = State::Raw;
        true
    }

    fn http(&mut self, out: &mut Vec<Event>) -> bool {
        let Some(end) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            if self.buf.len() > MAX_HTTP_HEADER {
                return self.fail(format!("HTTP header longer than {MAX_HTTP_HEADER} bytes"), out);
            }
            return false;
        };
        let header: Vec<u8> = self.buf.drain(..end + 4).collect();
        let upgrade = is_upgrade(self.side, &header);
        out.push(Event::Http(header));
        self.state = if upgrade { State::Frames } else { State::Raw };
        true
    }

    /// Parses one frame if the buffer holds all of it. Returns whether anything was consumed.
    fn frame(&mut self, out: &mut Vec<Event>) -> bool {
        let b = &self.buf;
        if b.len() < 2 {
            return false;
        }
        let (fin, rsv, opcode) = (b[0] & 0x80 != 0, b[0] & 0x70, b[0] & 0x0f);
        let (masked, len7) = (b[1] & 0x80 != 0, b[1] & 0x7f);
        if rsv != 0 {
            return self.fail(format!("RSV bits {rsv:#04x} set: no extension was negotiated"), out);
        }
        if masked != (self.side == Side::Client) {
            return self.fail(format!("mask bit {masked} on a {:?} frame", self.side), out);
        }
        let (len, mut at) = match len7 {
            126 if b.len() >= 4 => (u16::from_be_bytes([b[2], b[3]]) as u64, 4),
            127 if b.len() >= 10 => (u64::from_be_bytes(b[2..10].try_into().unwrap()), 10),
            126 | 127 => return false,
            n => (n as u64, 2),
        };
        if len > self.max {
            return self.fail(format!("frame length {len} above {}", self.max), out);
        }
        let key = if masked {
            if b.len() < at + 4 {
                return false;
            }
            at += 4;
            Some([b[at - 4], b[at - 3], b[at - 2], b[at - 1]])
        } else {
            None
        };
        let total = at + len as usize;
        if b.len() < total {
            return false;
        }
        let mut payload: Vec<u8> = self.buf[at..total].to_vec();
        if let Some(k) = key {
            payload.iter_mut().enumerate().for_each(|(i, x)| *x ^= k[i % 4]);
        }
        // Checks that need the whole frame come after the length check, so an incomplete frame
        // is never reported as an error.
        match opcode {
            8..=10 => {
                if !fin || len > 125 {
                    return self.fail(format!("control frame {opcode}: fin {fin}, length {len}"), out);
                }
                self.buf.drain(..total);
                out.push(Event::Control { opcode, payload });
            }
            0 => {
                let Some((_, acc)) = self.partial.as_mut() else {
                    return self.fail("continuation frame without a start".into(), out);
                };
                if acc.len() as u64 + len > self.max {
                    return self.fail(format!("message length above {}", self.max), out);
                }
                acc.extend_from_slice(&payload);
                self.buf.drain(..total);
                if fin {
                    let (op, data) = self.partial.take().unwrap();
                    out.push(message(op, data));
                }
            }
            1 | 2 => {
                if self.partial.is_some() {
                    return self.fail("new data frame inside a fragmented message".into(), out);
                }
                self.buf.drain(..total);
                if fin {
                    out.push(message(opcode, payload));
                } else {
                    self.partial = Some((opcode, payload));
                }
            }
            _ => return self.fail(format!("reserved opcode {opcode}"), out),
        }
        true
    }
}

fn message(opcode: u8, data: Vec<u8>) -> Event {
    if opcode == 1 {
        Event::Text(data)
    } else {
        Event::Binary(data)
    }
}

/// A client header that asks for `Upgrade: websocket`, or a server's `101` answer.
fn is_upgrade(side: Side, header: &[u8]) -> bool {
    let text = String::from_utf8_lossy(header).to_ascii_lowercase();
    match side {
        Side::Client => text.lines().any(|l| {
            l.split_once(':').is_some_and(|(k, v)| k.trim() == "upgrade" && v.trim() == "websocket")
        }),
        Side::Server => text.lines().next().is_some_and(|l| l.split_whitespace().nth(1) == Some("101")),
    }
}
