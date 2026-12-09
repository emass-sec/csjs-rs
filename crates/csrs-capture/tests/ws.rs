// SPDX-License-Identifier: GPL-3.0-or-later
//! The passive WebSocket parser on synthetic streams: frames are built here by hand from RFC 6455
//! section 5.2, so the tests do not depend on the parser's own encoder.

use csrs_capture::ws::{Event, Parser, Side};

const UPGRADE_REQUEST: &[u8] = b"GET /ws HTTP/1.1\r\nHost: s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
const UPGRADE_RESPONSE: &[u8] = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";

/// One frame: FIN bit, opcode, optional mask key, payload (given unmasked).
fn frame(fin: bool, opcode: u8, mask: Option<[u8; 4]>, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![(fin as u8) << 7 | opcode];
    let m = (mask.is_some() as u8) << 7;
    match payload.len() {
        n if n < 126 => f.push(m | n as u8),
        n if n <= 0xffff => {
            f.push(m | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(m | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(k) => {
            f.extend_from_slice(&k);
            f.extend(payload.iter().enumerate().map(|(i, b)| b ^ k[i % 4]));
        }
        None => f.extend_from_slice(payload),
    }
    f
}

fn datagram(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

fn parse_all(side: Side, stream: &[u8]) -> Vec<Event> {
    let mut p = Parser::new(side);
    let mut out = Vec::new();
    p.push(stream, &mut out);
    out
}

fn parse_bytewise(side: Side, stream: &[u8]) -> Vec<Event> {
    let mut p = Parser::new(side);
    let mut out = Vec::new();
    for b in stream {
        p.push(core::slice::from_ref(b), &mut out);
    }
    out
}

const KEY: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];

fn client_stream() -> (Vec<u8>, Vec<Event>) {
    let (a, b, c) = (datagram(20, 1), datagram(300, 2), datagram(70_000, 3));
    let mut s = UPGRADE_REQUEST.to_vec();
    s.extend(frame(true, 2, Some(KEY), &a));
    s.extend(frame(true, 2, Some([1, 2, 3, 4]), &b)); // 16-bit length
    s.extend(frame(true, 2, Some(KEY), &c)); // 64-bit length
    let expected = vec![
        Event::Http(UPGRADE_REQUEST.to_vec()),
        Event::Binary(a),
        Event::Binary(b),
        Event::Binary(c),
    ];
    (s, expected)
}

#[test]
fn client_frames_all_length_forms() {
    let (s, expected) = client_stream();
    assert_eq!(parse_all(Side::Client, &s), expected);
}

#[test]
fn byte_at_a_time_equals_whole() {
    let (s, expected) = client_stream();
    assert_eq!(parse_bytewise(Side::Client, &s), expected);
    // Every two-piece split of a shorter stream too.
    let mut s = UPGRADE_RESPONSE.to_vec();
    s.extend(frame(true, 2, None, &datagram(130, 9)));
    s.extend(frame(true, 9, None, b"hi"));
    let whole = parse_all(Side::Server, &s);
    for cut in 0..=s.len() {
        let mut p = Parser::new(Side::Server);
        let mut out = Vec::new();
        p.push(&s[..cut], &mut out);
        p.push(&s[cut..], &mut out);
        assert_eq!(out, whole, "split at {cut}");
    }
}

#[test]
fn fragmented_message_with_interleaved_ping() {
    let d = datagram(50, 4);
    let mut s = UPGRADE_RESPONSE.to_vec();
    s.extend(frame(false, 2, None, &d[..10]));
    s.extend(frame(true, 9, None, b"ping"));
    s.extend(frame(false, 0, None, &d[10..30]));
    s.extend(frame(true, 0, None, &d[30..]));
    let ev = parse_all(Side::Server, &s);
    assert_eq!(
        ev,
        vec![
            Event::Http(UPGRADE_RESPONSE.to_vec()),
            Event::Control { opcode: 9, payload: b"ping".to_vec() },
            Event::Binary(d)
        ]
    );
}

#[test]
fn text_and_close_are_reported() {
    let mut s = UPGRADE_RESPONSE.to_vec();
    s.extend(frame(true, 1, None, b"hello"));
    s.extend(frame(true, 8, None, &[0x03, 0xe8]));
    assert_eq!(
        parse_all(Side::Server, &s)[1..],
        [Event::Text(b"hello".to_vec()), Event::Control { opcode: 8, payload: vec![0x03, 0xe8] }]
    );
}

#[test]
fn wrong_masking_for_the_side_is_an_error() {
    // RFC 6455 5.1: a client masks every frame, a server masks none.
    let mut s = UPGRADE_REQUEST.to_vec();
    s.extend(frame(true, 2, None, b"abcd"));
    let ev = parse_all(Side::Client, &s);
    assert!(matches!(&ev[1], Event::Error(e) if e.contains("mask")), "{ev:?}");
    let mut s = UPGRADE_RESPONSE.to_vec();
    s.extend(frame(true, 2, Some(KEY), b"abcd"));
    let ev = parse_all(Side::Server, &s);
    assert!(matches!(&ev[1], Event::Error(e) if e.contains("mask")), "{ev:?}");
}

#[test]
fn compressed_frames_are_refused_then_raw() {
    // RSV1 means permessage-deflate, which the engine never negotiates (no extensions in
    // net_websocket.c); the parser reports it and passes the rest through as raw bytes.
    let mut s = UPGRADE_RESPONSE.to_vec();
    let mut f = frame(true, 2, None, b"abcd");
    f[0] |= 0x40;
    s.extend(&f);
    s.extend(b"tail");
    let ev = parse_all(Side::Server, &s);
    assert!(matches!(&ev[1], Event::Error(e) if e.contains("RSV")), "{ev:?}");
    let raw: Vec<u8> = ev[2..].iter().flat_map(|e| if let Event::Raw(b) = e { b.clone() } else { vec![] }).collect();
    assert_eq!(raw, [f, b"tail".to_vec()].concat());
}

#[test]
fn protocol_errors() {
    let cases: [(&str, Vec<u8>); 4] = [
        ("continuation without a start", frame(true, 0, None, b"x")),
        ("reserved opcode", frame(true, 3, None, b"x")),
        ("fragmented control frame", frame(false, 9, None, b"x")),
        ("control frame over 125 bytes", frame(true, 10, None, &[0; 126])),
    ];
    for (what, f) in cases {
        let mut s = UPGRADE_RESPONSE.to_vec();
        s.extend(f);
        let ev = parse_all(Side::Server, &s);
        assert!(matches!(&ev[1], Event::Error(_)), "{what}: {ev:?}");
    }
}

#[test]
fn plain_http_is_not_parsed_as_frames() {
    // /healthz: a request without Upgrade, answered 200 with a body.
    let req = b"GET /healthz HTTP/1.1\r\nHost: s\r\n\r\n";
    let ev = parse_all(Side::Client, req);
    assert_eq!(ev, vec![Event::Http(req.to_vec())]);
    let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
    let ev = parse_all(Side::Server, resp);
    assert_eq!(ev, vec![Event::Http(resp[..resp.len() - 2].to_vec()), Event::Raw(b"ok".to_vec())]);
}

#[test]
fn oversized_length_is_refused() {
    let mut s = UPGRADE_RESPONSE.to_vec();
    s.push(0x82);
    s.push(127);
    s.extend_from_slice(&(1u64 << 40).to_be_bytes());
    let ev = parse_all(Side::Server, &s);
    assert!(matches!(&ev[1], Event::Error(e) if e.contains("length")), "{ev:?}");
}
