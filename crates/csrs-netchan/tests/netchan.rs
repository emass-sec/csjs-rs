// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthetic tests for csrs-netchan. Every packet is built here, from the format described in the
//! crate docs; captures are never used as fixtures.

use csrs_bitio::{BitReader, BitWriter};
use csrs_netchan::chan::{BlockSizes, Config, Drop, Netchan, Sock, NET_MAX_MESSAGE};
use csrs_netchan::cookie::{self, ClientEcho, Negotiated};
use csrs_netchan::info::{hex16_to_u64, q_atoi};
use csrs_netchan::packet::{self, Frag, Header, Layout, FRAGMENTS, RELIABLE};
use csrs_netchan::random::Scripted;
use csrs_netchan::split::{Reassembler, SplitError, Splitter};

const QPORT: u16 = 27005;
const COOKIE: u64 = 0x0123_4567_89ab_cdef;
const SIZES: BlockSizes = BlockSizes { frag: 200, split: 1400, unreliable: NET_MAX_MESSAGE };

fn config(sock: Sock, use_cookie: bool) -> Config {
    Config { sock, qport: QPORT, use_lzss: true, use_cookie, local: false, sequence_window: 256 }
}

/// A server channel (first sequence 1000) and a client channel, both with `cookie` if given.
fn pair(cookie: Option<u64>) -> (Netchan, Netchan) {
    let mut s = Netchan::setup(config(Sock::Server, cookie.is_some()), &mut Scripted::new(&[1000]));
    let mut c = Netchan::setup(config(Sock::Client, cookie.is_some()), &mut Scripted::new(&[]));
    if let Some(k) = cookie {
        s.set_cookie(k);
        c.set_cookie(k);
    }
    (s, c)
}

fn message_bytes(a: &csrs_netchan::chan::Accepted) -> Vec<u8> {
    let m = a.message.as_ref().expect("message");
    let mut r = BitReader::with_bits(&m.data, m.end_bit);
    r.seek(m.start_bit).unwrap();
    r.read_bits(m.end_bit - m.start_bit).unwrap()
}

// ---- cookie negotiation -------------------------------------------------------------------

#[test]
fn handshake_generates_negotiates_echoes_and_serializes_the_cookie() {
    // The client's draw: four 16-bit values, packed big-endian.
    let c = cookie::client_cookie(&mut Scripted::new(&[0x0123, 0x4567, 0x89ab, 0xcdef]));
    assert_eq!(c, COOKIE);
    let protinfo = format!("\\uuid\\x\\qport\\{QPORT}\\ext\\3\\cookie\\{}", cookie::format_cookie(c));
    assert!(protinfo.ends_with("\\cookie\\0123456789abcdef"));

    let n = cookie::server_negotiate(&protinfo).unwrap();
    assert_eq!(n, Negotiated { qport: QPORT as i32, extensions: 3, cookie: Some(COOKIE) });
    let reply = cookie::server_reply(&n, false, -126068298);
    assert_eq!(reply, "client_connect \\ext\\3\\cheats\\0\\challenge\\-126068298\\cookie\\0123456789abcdef");

    let info = reply.strip_prefix("client_connect ").unwrap();
    assert_eq!(cookie::client_check_reply(c, info), ClientEcho::Accept { use_cookie: true, cookie: COOKIE });
    // Low dword, then high dword, each little-endian.
    assert_eq!(cookie::wire_bytes(COOKIE), [0xef, 0xcd, 0xab, 0x89, 0x67, 0x45, 0x23, 0x01]);
}

#[test]
fn server_rejects_a_missing_or_malformed_cookie_and_masks_extensions() {
    let reject = "client advertised NET_EXT_NETCHAN_COOKIE but did not supply a cookie\n";
    for info in ["\\ext\\2", "\\ext\\3\\cookie\\", "\\ext\\2\\cookie\\0123456789abcde", "\\ext\\2\\cookie\\0123456789abcdef0"] {
        assert_eq!(cookie::server_negotiate(info).unwrap_err().0, reject, "{info}");
    }
    // `ext` goes through Q_atoi: hex and leading spaces count.
    assert!(cookie::server_negotiate("\\ext\\0x2").is_err());
    assert!(cookie::server_negotiate("\\ext\\  2").is_err());
    // Split size only: no cookie. Unknown bits are dropped.
    let n = cookie::server_negotiate("\\qport\\5\\ext\\1").unwrap();
    assert_eq!((n.extensions, n.cookie, n.qport), (1, None, 5));
    let n = cookie::server_negotiate("\\ext\\7\\cookie\\00000000000000ff").unwrap();
    assert_eq!((n.extensions, n.cookie), (3, Some(0xff)));
    // No `ext` at all: an older client.
    let n = cookie::server_negotiate("\\qport\\5").unwrap();
    assert_eq!((n.extensions, n.cookie), (0, None));
    assert_eq!(cookie::server_reply(&n, true, 7), "client_connect \\ext\\0\\cheats\\1\\challenge\\7");
}

#[test]
fn hex_conversion_keeps_the_engine_quirk_for_bad_digits() {
    assert_eq!(hex16_to_u64(b"0123456789ABCDEF"), COOKIE);
    // A bad low digit ORs in 0x30 ('0'); a bad high digit contributes nothing.
    assert_eq!(hex16_to_u64(b"0123456789abcdeg"), 0x0123_4567_89ab_cdf0);
    assert_eq!(hex16_to_u64(b"g123456789abcdef"), COOKIE);
    assert_eq!(hex16_to_u64(b"zzzzzzzzzzzzzzzz"), 0x3030_3030_3030_3030);
}

#[test]
fn q_atoi_matches_the_engine() {
    assert_eq!(q_atoi("49"), 49);
    assert_eq!(q_atoi("  -12x"), -12);
    assert_eq!(q_atoi("0x1F"), 31);
    assert_eq!(q_atoi("-0x10"), -16);
    assert_eq!(q_atoi("'A"), 65);
    assert_eq!(q_atoi(""), 0);
    assert_eq!(q_atoi("abc"), 0);
}

#[test]
fn client_ignores_a_missing_or_wrong_echo() {
    let base = "\\ext\\3\\cheats\\0\\challenge\\1";
    assert_eq!(cookie::client_check_reply(COOKIE, base), ClientEcho::Ignore("missing cookie echo"));
    let wrong = format!("{base}\\cookie\\0123456789abcdee");
    assert_eq!(cookie::client_check_reply(COOKIE, &wrong), ClientEcho::Ignore("invalid cookie echo"));
    // A server without the extension: the client drops its cookie.
    assert_eq!(cookie::client_check_reply(COOKIE, "\\ext\\1"), ClientEcho::Accept { use_cookie: false, cookie: 0 });
    // A client that sent none (pending 0) follows the server's `ext` with cookie 0.
    assert_eq!(cookie::client_check_reply(0, base), ClientEcho::Accept { use_cookie: true, cookie: 0 });
}

// ---- packets with and without the cookie ------------------------------------------------

#[test]
fn reliable_message_round_trip_with_cookie_and_ack() {
    let (mut s, mut c) = pair(Some(COOKIE));
    s.message().write_string(b"hello");
    let d = s.transmit(&[], 0, SIZES).unwrap();
    assert_eq!(&d[..8], &cookie::wire_bytes(COOKIE));
    let h = packet::parse_header(&d, Layout { cookie: true, qport: false });
    assert_eq!((h.sequence(), h.reliable(), h.has_fragments(), h.ack()), (1000, true, false, 0));

    let a = c.process(&d).unwrap();
    assert_eq!(message_bytes(&a), b"hello\0");
    assert!(s.reliable_length > 0);
    // The client's next packet acknowledges it; the server then clears its reliable buffer.
    let ack = c.transmit(&[], 0, SIZES).unwrap();
    let h = packet::parse_header(&ack, Layout { cookie: true, qport: true });
    assert_eq!((h.sequence(), h.ack(), h.reliable_ack(), h.qport), (1, 1000, true, Some(QPORT)));
    s.process(&ack).unwrap();
    assert_eq!(s.reliable_length, 0);
}

#[test]
fn reliable_data_is_resent_once_a_later_packet_is_acknowledged_without_it() {
    let (mut s, mut c) = pair(Some(COOKIE));
    s.message().write_string(b"again");
    let first = s.transmit(&[], 0, SIZES).unwrap(); // sequence 1000, reliable: lost
    let later = s.transmit(&[], 0, SIZES).unwrap(); // sequence 1001: not a resend yet
    assert!(!packet::parse_header(&later, Layout { cookie: true, qport: false }).reliable());
    c.process(&later).unwrap();
    // The client acknowledges 1001 with its reliable bit unchanged: 1000's reliable data was lost.
    s.process(&c.transmit(&[], 0, SIZES).unwrap()).unwrap();
    let again = s.transmit(&[], 0, SIZES).unwrap();
    assert!(packet::parse_header(&again, Layout { cookie: true, qport: false }).reliable());
    assert_eq!(first[16..], again[16..], "same reliable payload");
    assert_eq!(message_bytes(&c.process(&again).unwrap()), b"again\0");
}

#[test]
fn cookie_valid_invalid_missing_truncated_and_previous_session() {
    let (mut s, mut c) = pair(Some(COOKIE));
    let p1 = c.transmit(&[], 0, SIZES).unwrap();
    s.process(&p1).unwrap();
    let at = s.incoming_sequence;

    // Another cookie.
    let (_, mut other) = pair(Some(COOKIE ^ 1));
    other.outgoing_sequence = 50;
    assert_eq!(s.process(&other.transmit(&[], 0, SIZES).unwrap()), Err(Drop::CookieMismatch { got: COOKIE ^ 1 }));
    // No cookie at all: the first 8 bytes (w1, w2) are read as the cookie.
    let (_, mut plain) = pair(None);
    plain.outgoing_sequence = 60;
    let p = plain.transmit(&[], 0, SIZES).unwrap();
    assert_eq!(p.len(), 16, "padded to 16 bytes");
    assert!(matches!(s.process(&p), Err(Drop::CookieMismatch { .. })));
    // Shorter than 16 bytes.
    let mut short = c.transmit(&[], 0, SIZES).unwrap();
    short.truncate(15);
    assert_eq!(s.process(&short), Err(Drop::Truncated));
    assert_eq!(s.incoming_sequence, at, "drops change nothing");

    // Reconnect: the server sets the slot up again with the new session's cookie. A packet still in
    // flight from the previous session is dropped; the new session's packets go through.
    let old_session = c.transmit(&[], 0, SIZES).unwrap();
    let new_cookie = cookie::client_cookie(&mut Scripted::new(&[0xfeed, 0xface, 0xcafe, 0xbeef]));
    let (mut s2, mut c2) = pair(Some(new_cookie));
    assert_eq!(s2.process(&old_session), Err(Drop::CookieMismatch { got: COOKIE }));
    s2.process(&c2.transmit(&[], 0, SIZES).unwrap()).unwrap();
    // And the old server's channel would reject the new session's packets.
    assert!(matches!(s.process(&c2.transmit(&[], 0, SIZES).unwrap()), Err(Drop::CookieMismatch { .. })));
}

#[test]
fn server_checks_the_qport() {
    let (mut s, _) = pair(None);
    let mut c = Netchan::setup(Config { qport: QPORT + 1, ..config(Sock::Client, false) }, &mut Scripted::new(&[]));
    assert_eq!(s.process(&c.transmit(&[], 0, SIZES).unwrap()), Err(Drop::QportMismatch { got: QPORT + 1 }));
}

#[test]
fn duplicates_and_out_of_order_packets_are_dropped() {
    let (mut s, mut c) = pair(Some(COOKIE));
    let p: Vec<_> = (0..4).map(|_| c.transmit(&[], 0, SIZES).unwrap()).collect();
    assert_eq!(s.process(&p[0]).unwrap().dropped, 0);
    assert_eq!(s.process(&p[0]), Err(Drop::Duplicate { sequence: 1 }));
    assert_eq!(s.process(&p[2]).unwrap().dropped, 1);
    assert_eq!(s.process(&p[1]), Err(Drop::OutOfOrder { sequence: 2, at: 3 }));
    assert_eq!(s.process(&p[3]).unwrap().dropped, 0);
}

#[test]
fn sequence_window_without_cookie_only() {
    for use_cookie in [false, true] {
        let (mut s, mut c) = pair(use_cookie.then_some(COOKIE));
        // The first packet may jump: the server's peer starts anywhere.
        c.outgoing_sequence = 5000;
        s.process(&c.transmit(&[], 0, SIZES).unwrap()).unwrap();
        c.outgoing_sequence = 5000 + 256;
        s.process(&c.transmit(&[], 0, SIZES).unwrap()).unwrap();
        c.outgoing_sequence = 5256 + 257;
        let r = s.process(&c.transmit(&[], 0, SIZES).unwrap());
        if use_cookie {
            assert!(r.is_ok(), "no window with the cookie");
        } else {
            assert_eq!(r, Err(Drop::Window { sequence: 5513, at: 5256 }));
        }
    }
}

#[test]
fn sequence_wraparound_behaves_as_in_the_engine() {
    let (mut s, mut c) = pair(Some(COOKIE));
    c.outgoing_sequence = (1 << 30) - 2;
    s.process(&c.transmit(&[], 0, SIZES).unwrap()).unwrap();
    s.process(&c.transmit(&[], 0, SIZES).unwrap()).unwrap();
    assert_eq!(s.incoming_sequence, (1 << 30) - 1);
    // Sequence 2^30 runs into the "fragments" flag: the sender writes it unmasked, the receiver
    // reads a fragment header out of the padding, and the masked sequence 0 is stale.
    let p = c.transmit(&[], 0, SIZES).unwrap();
    let h = packet::parse_header(&p, Layout { cookie: true, qport: true });
    assert!(h.has_fragments() && h.sequence() == 0);
    assert_eq!(s.process(&p), Err(Drop::OutOfOrder { sequence: 0, at: (1 << 30) - 1 }));
    // 32-bit unsigned wrap of the counter itself.
    c.outgoing_sequence = u32::MAX;
    c.transmit(&[], 0, SIZES).unwrap();
    assert_eq!(c.outgoing_sequence, 0);
    // The server's first sequence comes from the injected randomness, in 1..2^27-1.
    let s = Netchan::setup(config(Sock::Server, true), &mut Scripted::new(&[(1 << 27) - 1]));
    assert_eq!(s.outgoing_sequence, (1 << 27) - 1);
}

#[test]
fn short_packets_are_padded_with_nops_unless_local() {
    let mut c = Netchan::setup(config(Sock::Client, false), &mut Scripted::new(&[]));
    let p = c.transmit(&[], 0, SIZES).unwrap();
    assert_eq!(p.len(), 16);
    assert!(p[10..].iter().all(|&b| b == 1), "clc_nop");
    let mut local = Netchan::setup(Config { local: true, ..config(Sock::Client, false) }, &mut Scripted::new(&[]));
    assert_eq!(local.transmit(&[], 0, SIZES).unwrap().len(), 10);
    let mut s = Netchan::setup(config(Sock::Server, false), &mut Scripted::new(&[9]));
    let p = s.transmit(&[], 0, SIZES).unwrap();
    assert_eq!((p.len(), &p[8..]), (16, &[1u8; 8][..]));
}

#[test]
fn unreliable_bits_follow_the_reliable_bits_unaligned() {
    let (mut s, mut c) = pair(Some(COOKIE));
    s.message().write_ubits(0b101, 3);
    let d = s.transmit(&[0xa5, 0x0f], 12, SIZES).unwrap();
    let a = c.process(&d).unwrap();
    let m = a.message.unwrap();
    let mut r = BitReader::with_bits(&m.data, m.end_bit);
    r.seek(m.start_bit).unwrap();
    assert_eq!(r.ubits(3).unwrap(), 0b101);
    assert_eq!(r.ubits(8).unwrap(), 0xa5);
    assert_eq!(r.ubits(4).unwrap(), 0xf);
}

// ---- fragments -----------------------------------------------------------------------------

fn compressible(n: usize) -> Vec<u8> {
    let words: [&[u8]; 5] = [b"sound/weapons/ak47-1.wav\0", b"models/player.mdl\0", b"sprites/", b"de_dust2", b"\x07\x01"];
    let mut x = 99u32;
    let mut v = Vec::new();
    while v.len() < n {
        x = x.wrapping_mul(1103515245).wrapping_add(12345);
        v.extend_from_slice(words[(x >> 16) as usize % 5]);
        v.push((x >> 8) as u8);
    }
    v.truncate(n);
    v
}

#[test]
fn fragmented_reliable_buffer_is_compressed_sent_and_reassembled() {
    let (mut s, mut c) = pair(Some(COOKIE));
    let original = compressible(6000);
    let mut msg = BitWriter::new(NET_MAX_MESSAGE);
    msg.write_bytes(&original);
    s.create_fragments(&msg, SIZES.frag);

    let mut sent_frags = 0;
    let mut assembled = None;
    for _ in 0..200 {
        let d = s.transmit(&[0x55], 8, SIZES).unwrap();
        let h = packet::parse_header(&d, Layout { cookie: true, qport: false });
        if h.has_fragments() {
            sent_frags += 1;
        }
        let a = c.process(&d).unwrap();
        // The unreliable byte survives the excision of the fragment data.
        assert_eq!(message_bytes(&a).last(), Some(&0x55));
        if let Some(r) = c.copy_normal_fragments() {
            assembled = Some(r.unwrap());
            break;
        }
        s.process(&c.transmit(&[], 0, SIZES).unwrap()).unwrap();
    }
    let a = assembled.expect("completed");
    assert_eq!(a.data, original);
    assert_eq!(a.lzss, Some(Ok(())));
    assert!(csrs_lzss::is_compressed(&a.raw) && a.raw.len() < original.len());
    assert_eq!(csrs_lzss::compress(&original).unwrap(), a.raw, "the compressed bytes are the engine's");
    assert_eq!(sent_frags, a.raw.len().div_ceil(SIZES.frag));
}

/// A client-to-server packet carrying one fragment of stream 0, built by hand.
fn frag_packet(seq: u32, index: u32, count: u32, data: &[u8]) -> Vec<u8> {
    let h = Header {
        cookie: None,
        w1: seq | RELIABLE | FRAGMENTS,
        w2: 0,
        qport: Some(QPORT),
        frags: Some([Some(Frag { flag: 1, fragid: index << 16 | count, offset: 0, length: data.len() as i32 * 8 }), None]),
        bits: 0,
        overflowed: false,
    };
    let mut p = packet::encode_header(&h);
    p.extend_from_slice(data);
    p
}

/// S4-R A1 (review M7, departure D2): fragments that never complete cannot make a server hold more than one engine
/// message per stream; a message of exactly that size still assembles.
#[test]
fn a_server_holds_at_most_one_message_of_fragments_per_stream() {
    let (mut s, _) = pair(None);
    let chunk = vec![7u8; 1300];
    for k in 1..=1000u32 {
        s.process(&frag_packet(k, k, 32767, &chunk)).unwrap();
        assert!(s.incoming_bytes(0) <= NET_MAX_MESSAGE, "fragment {k}: {} held", s.incoming_bytes(0));
    }
    assert!(!s.incoming_ready(0));
    let (mut s, _) = pair(None);
    let n = NET_MAX_MESSAGE.div_ceil(1300) as u32;
    for k in 1..=n {
        let len = if k == n { NET_MAX_MESSAGE - 1300 * (n as usize - 1) } else { 1300 };
        s.process(&frag_packet(k, k, n, &chunk[..len])).unwrap();
    }
    assert_eq!(s.take_stream(0).map(|v| v.len()), Some(NET_MAX_MESSAGE));
    assert_eq!(s.incoming_bytes(0), 0);
}

#[test]
fn fragment_reassembly_in_order_retransmitted_and_out_of_order() {
    // In order.
    let (mut s, _) = pair(None);
    let a = s.process(&frag_packet(1, 1, 2, b"AAAA")).unwrap();
    assert!(a.message.is_none(), "nothing but the fragment");
    assert!(!s.incoming_ready(0));
    assert!(!s.process(&frag_packet(2, 2, 2, b"BBBB")).unwrap().fragment_gap);
    assert_eq!(s.take_stream(0).unwrap(), b"AAAABBBB");

    // The first fragment again (a resend with a new sequence): it replaces the stored data and is
    // not counted twice.
    let (mut s, _) = pair(None);
    s.process(&frag_packet(1, 1, 2, b"aaaa")).unwrap();
    s.process(&frag_packet(2, 1, 2, b"AAAA")).unwrap();
    assert!(!s.incoming_ready(0));
    s.process(&frag_packet(3, 2, 2, b"BBBB")).unwrap();
    assert_eq!(s.take_stream(0).unwrap(), b"AAAABBBB");

    // Out of order: the list insert never compares with the head, so fragment 1 after fragment 2
    // lands behind it. The buffer is complete but in the wrong order, and the gap is reported.
    let (mut s, _) = pair(None);
    s.process(&frag_packet(1, 2, 2, b"BBBB")).unwrap();
    assert!(s.process(&frag_packet(2, 1, 2, b"AAAA")).unwrap().fragment_gap);
    assert_eq!(s.take_stream(0).unwrap(), b"BBBBAAAA");
    // With three, a later lower id does sort after the head.
    let (mut s, _) = pair(None);
    s.process(&frag_packet(1, 1, 3, b"1")).unwrap();
    s.process(&frag_packet(2, 3, 3, b"3")).unwrap();
    s.process(&frag_packet(3, 2, 3, b"2")).unwrap();
    assert_eq!(s.take_stream(0).unwrap(), b"123");
}

#[test]
fn fragment_headers_are_validated() {
    let (mut s, _) = pair(None);
    let mut bad = |f: Frag, extra: usize| {
        let h = Header { cookie: None, w1: 1 | RELIABLE | FRAGMENTS, w2: 0, qport: Some(QPORT), frags: Some([Some(f), None]), bits: 0, overflowed: false };
        let mut p = packet::encode_header(&h);
        p.extend(std::iter::repeat_n(0, extra));
        s.process(&p)
    };
    let ok = Frag { flag: 1, fragid: 1 << 16 | 1, offset: 0, length: 32 };
    assert_eq!(bad(Frag { offset: -8, ..ok }, 4), Err(Drop::BadFragments));
    assert_eq!(bad(Frag { length: 64000 * 8 + 8, ..ok }, 4), Err(Drop::BadFragments));
    assert_eq!(bad(Frag { fragid: 32768 << 16 | 1, ..ok }, 4), Err(Drop::BadFragments));
    assert_eq!(bad(ok, 3), Err(Drop::BadFragments), "runs past the packet");
    assert!(bad(ok, 4).is_ok());
}

/// Regression (S3 task 7, `fuzz/` target `netchan`): stream 1 is cut after stream 0, its offset
/// reduced by stream 0's length. Each fragment passes the engine's own check against the whole
/// packet, but where it is actually cut it lies before the payload or past the shortened end;
/// the engine would read and write outside its buffer. Dropped here (deliberate deviation, see
/// `packet::validate`); the two-stream layout honest senders use still passes.
#[test]
fn second_fragment_is_checked_where_it_is_cut() {
    let (mut s, _) = pair(None);
    let mut seq = 0;
    let mut two = |f0: Frag, f1: Frag, extra: usize| {
        seq += 1;
        let h = Header { cookie: None, w1: seq | RELIABLE | FRAGMENTS, w2: 0, qport: Some(QPORT), frags: Some([Some(f0), Some(f1)]), bits: 0, overflowed: false };
        let mut p = packet::encode_header(&h);
        p.extend(std::iter::repeat_n(0x5a, extra));
        let total = p.len() * 8;
        let hb = packet::parse_header(&p, Layout { cookie: false, qport: true });
        (packet::validate(&hb, total), s.process(&p).map(|_| ()))
    };
    let f = |offset: i32, length: i32| Frag { flag: 1, fragid: 1 << 16 | 1, offset, length };
    // Honest: stream 1 right after stream 0.
    assert_eq!(two(f(0, 64), f(64, 32), 12), (true, Ok(())));
    // Stream 1 inside stream 0: its start falls before the payload (the 36-byte header is
    // shorter than stream 0's 400 bytes, so in the engine the start bit is negative).
    assert_eq!(two(f(0, 3200), f(0, 8), 400), (false, Err(Drop::BadFragments)));
    // A stream 0 of 60 bits: after the cut the packet no longer ends on a byte, and stream 1 runs
    // into the last, partial byte, which the engine reads as zeros chunk by chunk.
    assert_eq!(two(f(0, 60), f(72, 64), 17), (false, Err(Drop::BadFragments)));
    assert_eq!(two(f(0, 60), f(64, 64), 17), (true, Ok(())));
}

#[test]
fn header_codec_round_trips() {
    let headers = [
        Header { cookie: Some(COOKIE), w1: 77, w2: 5 | RELIABLE, qport: None, frags: None, bits: 128, overflowed: false },
        Header { cookie: None, w1: 9 | RELIABLE, w2: 8, qport: Some(1), frags: None, bits: 80, overflowed: false },
        Header {
            cookie: Some(1),
            w1: 3 | RELIABLE | FRAGMENTS,
            w2: 2,
            qport: Some(65535),
            frags: Some([None, Some(Frag { flag: 1, fragid: 4 << 16 | 9, offset: 13, length: 1600 })]),
            bits: (8 + 8 + 2 + 1 + 13) * 8,
            overflowed: false,
        },
    ];
    for h in headers {
        let bytes = packet::encode_header(&h);
        let layout = Layout { cookie: h.cookie.is_some(), qport: h.qport.is_some() };
        assert_eq!(packet::parse_header(&bytes, layout), h);
    }
    // A short packet reads zeros, like the engine.
    let h = packet::parse_header(&[1, 0, 0, 0, 2], Layout { cookie: false, qport: false });
    assert_eq!((h.w1, h.w2, h.overflowed), (1, 0, true));
    assert_eq!(packet::classify(&[0xff; 4]), packet::Class::OutOfBand);
    assert_eq!(packet::classify(&[0xfe, 0xff, 0xff, 0xff]), packet::Class::Split);
    assert_eq!(packet::classify(&[1, 2, 3]), packet::Class::Runt);
    assert_eq!(packet::out_of_band(b"info"), b"\xff\xff\xff\xffinfo");
}

// ---- split datagrams -----------------------------------------------------------------------

#[test]
fn split_datagrams_reassemble_in_any_order_and_restart_on_a_new_sequence() {
    let data: Vec<u8> = (0..3000u32).map(|i| (i * 7) as u8).collect();
    let mut sp = Splitter::default();
    assert_eq!(sp.split(&data[..1400], 1400), vec![data[..1400].to_vec()], "fits");
    let pieces = sp.split(&data, 1400);
    assert_eq!(pieces.len(), 3);
    assert_eq!(&pieces[0][..10], &[0xfe, 0xff, 0xff, 0xff, 1, 0, 0, 0, 3, 0]);
    assert_eq!(&pieces[2][8..10], &[3, 2]);

    let mut r = Reassembler::default();
    assert_eq!(r.push(&pieces[2], 1400), Ok(None));
    assert_eq!(r.push(&pieces[2], 1400), Ok(None), "duplicate not counted");
    assert_eq!(r.push(&pieces[0], 1400), Ok(None));
    assert_eq!(r.push(&pieces[1], 1400), Ok(Some(data.clone())));

    // A new datagram's piece abandons an unfinished one.
    let a = sp.split(&data, 1400);
    let b = sp.split(&data[..2000], 1400);
    assert_eq!(r.push(&a[0], 1400), Ok(None));
    assert_eq!(r.push(&b[1], 1400), Ok(None));
    assert_eq!(r.push(&b[0], 1400), Ok(Some(data[..2000].to_vec())));

    let mut bad = pieces[0].clone();
    bad[8..10].copy_from_slice(&[3, 3]);
    assert_eq!(r.push(&bad, 1400), Err(SplitError::Malformed { number: 3, count: 3 }));
}

/// `Netchan_Clear` at a level change: the reliable message in flight and the fragment queues are dropped, the
/// sequences kept, and the channel goes on carrying new reliable data (S4 6e, map changes with clients).
#[test]
fn clear_drops_what_is_in_flight_and_keeps_the_sequences() {
    let (mut s, mut c) = pair(Some(COOKIE));
    s.message().write_string(b"lost at the change");
    let _ = s.transmit(&[], 0, SIZES).unwrap(); // in flight, never acknowledged
    let mut big = BitWriter::new(2000);
    big.write_bytes(&[7u8; 1000]);
    s.create_fragments(&big, 200);
    assert!(s.reliable_pending());
    let seq = s.outgoing_sequence;
    s.clear();
    assert!(!s.reliable_pending(), "nothing reliable left");
    assert_eq!(s.outgoing_sequence, seq, "sequences kept");
    s.message().write_string(b"after");
    let d = s.transmit(&[], 0, SIZES).unwrap();
    let h = packet::parse_header(&d, Layout { cookie: true, qport: false });
    assert!(h.reliable() && !h.has_fragments());
    assert_eq!(message_bytes(&c.process(&d).unwrap()), b"after\0");
}
