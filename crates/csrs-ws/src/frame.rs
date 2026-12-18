// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing WebSocket frames (RFC 6455 section 5.2): FIN set, no extension bits, the shortest length form; masked
//! with `key` when the writer is a client (section 5.3), unmasked when it is a server.

pub const OP_TEXT: u8 = 1;
pub const OP_BINARY: u8 = 2;
pub const OP_CLOSE: u8 = 8;
pub const OP_PING: u8 = 9;
pub const OP_PONG: u8 = 10;

/// One complete frame.
pub fn encode(opcode: u8, payload: &[u8], key: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0f));
    let mask = if key.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => out.push(mask | n as u8),
        n if n <= 0xffff => {
            out.push(mask | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(mask | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match key {
        Some(k) => {
            out.extend_from_slice(&k);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ k[i % 4]));
        }
        None => out.extend_from_slice(payload),
    }
    out
}

/// A close frame with a status code (section 5.5.1).
pub fn close(code: u16, key: Option<[u8; 4]>) -> Vec<u8> {
    encode(OP_CLOSE, &code.to_be_bytes(), key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{Event, Parser, Side};

    #[test]
    fn rfc_6455_examples() {
        // Section 5.7: an unmasked "Hello" from the server, a masked one from the client.
        assert_eq!(encode(OP_TEXT, b"Hello", None), [0x81, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f]);
        assert_eq!(encode(OP_TEXT, b"Hello", Some([0x37, 0xfa, 0x21, 0x3d])), [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58]);
        // 256 bytes use the 16-bit form, 64 KiB the 64-bit one.
        assert_eq!(&encode(OP_BINARY, &[0; 256], None)[..4], [0x82, 0x7E, 0x01, 0x00]);
        assert_eq!(&encode(OP_BINARY, &[0; 65536], None)[..10], [0x82, 0x7F, 0, 0, 0, 0, 0, 1, 0, 0]);
    }

    #[test]
    fn frames_round_trip_through_the_parser() {
        for (side, key) in [(Side::Server, None), (Side::Client, Some([1, 2, 3, 4]))] {
            let mut p = Parser::new(side);
            let mut out = Vec::new();
            let hello: &[u8] = if side == Side::Client { b"GET /ws HTTP/1.1\r\nUpgrade: websocket\r\n\r\n" } else { b"HTTP/1.1 101 Switching Protocols\r\n\r\n" };
            p.push(hello, &mut out);
            for n in [0usize, 4, 125, 126, 1400, 65535] {
                let data: Vec<u8> = (0..n).map(|i| i as u8).collect();
                p.push(&encode(OP_BINARY, &data, key), &mut out);
                assert_eq!(out.last(), Some(&Event::Binary(data)));
            }
        }
    }
}
