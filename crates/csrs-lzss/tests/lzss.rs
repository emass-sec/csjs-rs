// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthetic tests for csrs-lzss. The vectors are worked out by hand from the format in
//! `engine/common/common.c:182-482`; captured fragments are the oracle (docs/s3-results.md).

use csrs_lzss::{compress, decompress, is_compressed, Decoded, Error};

#[derive(Debug, PartialEq)]
enum Tok {
    Lit(u8),
    Match { distance: usize, len: usize },
}

/// An independent reading of the token stream, to check the compressor's choices.
fn tokens(c: &[u8]) -> Vec<Tok> {
    let mut v = Vec::new();
    let mut at = 8;
    loop {
        let cmd = c[at];
        at += 1;
        for bit in 0..8 {
            if cmd >> bit & 1 == 1 {
                let (hi, lo) = (c[at] as usize, c[at + 1] as usize);
                at += 2;
                let len = (lo & 15) + 1;
                if len == 1 {
                    return v;
                }
                v.push(Tok::Match { distance: (hi << 4 | lo >> 4) + 1, len });
            } else {
                v.push(Tok::Lit(c[at]));
                at += 1;
            }
        }
    }
}

fn header(n: u32) -> Vec<u8> {
    let mut h = b"LZSS".to_vec();
    h.extend_from_slice(&n.to_le_bytes());
    h
}

fn rt(input: &[u8]) -> Option<Vec<u8>> {
    let c = compress(input)?;
    let d = decompress(&c, 1 << 20).unwrap();
    assert_eq!(d.data, input);
    assert_eq!(d.end, c.len());
    Some(c)
}

#[test]
fn hand_vector_period_three() {
    // 64 bytes of "abc": three literals, then matches at distance 3 of 16, 16, 16, 13 (the last is
    // cut by the end of the input). 7 tokens, so the terminator's flag is bit 7 of the same command byte.
    let input: Vec<u8> = b"abc".iter().cycle().take(64).copied().collect();
    let mut want = header(64);
    want.extend_from_slice(&[0xf8, b'a', b'b', b'c', 0x00, 0x2f, 0x00, 0x2f, 0x00, 0x2f, 0x00, 0x2c, 0, 0]);
    assert_eq!(rt(&input).unwrap(), want);
}

#[test]
fn hand_vector_full_command_byte_gets_a_new_one_for_the_terminator() {
    // 47 bytes of "abcde": 5 literals and matches of 16, 16, 10 at distance 5 = 8 tokens exactly,
    // so the terminator needs a new command byte, 0x01.
    let input: Vec<u8> = b"abcde".iter().cycle().take(47).copied().collect();
    let mut want = header(47);
    want.extend_from_slice(&[0xe0, b'a', b'b', b'c', b'd', b'e', 0x00, 0x4f, 0x00, 0x4f, 0x00, 0x49, 0x01, 0, 0]);
    assert_eq!(rt(&input).unwrap(), want);
}

#[test]
fn terminator_flag_position_for_every_group_fill() {
    // k literals of distinct bytes followed by a long run: the run gives a literal and then
    // distance-1 matches. Every command-byte fill level is reached for some k.
    for k in 0..20usize {
        let mut input: Vec<u8> = (0..k as u8).map(|b| b.wrapping_mul(37).wrapping_add(100)).collect();
        input.extend(std::iter::repeat_n(b'z', 120));
        let c = rt(&input).unwrap();
        let t = tokens(&c);
        assert_eq!(t.iter().filter(|x| matches!(x, Tok::Lit(_))).count(), k + 1, "k={k}");
        assert!(t[k + 1..].iter().all(|x| matches!(x, Tok::Match { distance: 1, .. })), "k={k}");
    }
}

#[test]
fn ties_go_to_the_newest_candidate() {
    // At the third "xyz" both earlier ones match 3 bytes; the chain is newest first and only a
    // strictly longer match replaces the first, so the distance is 4, not 8.
    let mut input = b"xyzQxyzRxyz".to_vec();
    input.extend(std::iter::repeat_n(b'0', 200));
    let t = tokens(&rt(&input).unwrap());
    assert_eq!(&t[..7], &[
        Tok::Lit(b'x'), Tok::Lit(b'y'), Tok::Lit(b'z'), Tok::Lit(b'Q'),
        Tok::Match { distance: 4, len: 3 }, Tok::Lit(b'R'), Tok::Match { distance: 4, len: 3 },
    ]);
}

#[test]
fn a_longer_older_match_beats_a_newer_shorter_one() {
    // At the second "abc..." the chain holds 9 (newest, 3 bytes match) and 0 (8 bytes match).
    let mut input = b"abcdefgh1abcX2abcdefgh".to_vec();
    input.extend(std::iter::repeat_n(b'.', 100));
    let t = tokens(&rt(&input).unwrap());
    assert!(t.contains(&Tok::Match { distance: 14, len: 8 }), "{t:?}");
}

#[test]
fn two_byte_matches_are_literals() {
    let mut input = b"ab_ab".to_vec();
    input.extend(std::iter::repeat_n(b'.', 60));
    let t = tokens(&rt(&input).unwrap());
    assert_eq!(&t[..5], &[Tok::Lit(b'a'), Tok::Lit(b'b'), Tok::Lit(b'_'), Tok::Lit(b'a'), Tok::Lit(b'b')]);
}

#[test]
fn window_reaches_exactly_4096_back() {
    let head = b"ABCDEFGHIJKLMNOP";
    for (gap, reachable) in [(4080usize, true), (4081, false)] {
        let mut input = head.to_vec();
        input.extend(std::iter::repeat_n(b'z', gap));
        input.extend_from_slice(head);
        let t = tokens(&rt(&input).unwrap());
        let far = t.contains(&Tok::Match { distance: head.len() + gap, len: 16 });
        assert_eq!(far, reachable, "gap {gap}");
        assert!(t.iter().all(|x| !matches!(x, Tok::Match { distance, .. } if *distance > 4096)));
    }
}

#[test]
fn engine_gives_up_like_the_c() {
    // 16 bytes or fewer: never compressed.
    assert_eq!(compress(&[b'a'; 16]), None);
    // 17 identical bytes: header, command, literal, one match already reach 17 - 16 = 1 byte.
    assert_eq!(compress(&[b'a'; 17]), None);
    // Incompressible data.
    let mut x = 12345u32;
    let noise: Vec<u8> = (0..1000).map(|_| { x = x.wrapping_mul(1103515245).wrapping_add(12345); (x >> 16) as u8 }).collect();
    assert_eq!(compress(&noise), None);
}

#[test]
fn round_trips_long_mixed_inputs() {
    let mut x = 7u32;
    let mut rnd = move || { x = x.wrapping_mul(1103515245).wrapping_add(12345); x >> 16 };
    for len in [100usize, 1000, 5000, 20000] {
        // Text-like: words from a small vocabulary, with some long-range repeats.
        let words: [&[u8]; 6] = [b"model ", b"sound/", b"weapons/", b"de_dust2 ", b".wav\0", b"player "];
        let mut input = Vec::new();
        while input.len() < len {
            input.extend_from_slice(words[(rnd() % 6) as usize]);
            if rnd() % 5 == 0 { input.push(rnd() as u8); }
        }
        input.truncate(len);
        let c = rt(&input).expect("compressible");
        assert!(c.len() < input.len());
    }
}

#[test]
fn decoder_errors() {
    assert_eq!(decompress(b"LZSS\x05\0\0\0", 100).unwrap_err(), Error::NotCompressed);
    assert!(!is_compressed(b"LZSX\x05\0\0\0\0"));
    let mut z = header(0);
    z.push(0);
    assert!(matches!(decompress(&z, 100), Err(Error::BadSize { .. })));
    let mut big = header(101);
    big.push(0);
    assert!(matches!(decompress(&big, 100), Err(Error::BadSize { .. })));
    // A match before any output.
    let mut far = header(3);
    far.extend_from_slice(&[0x01, 0x00, 0x02]);
    assert!(matches!(decompress(&far, 100), Err(Error::BadDistance { .. })));
    // A match token starting on the last byte (the engine over-reads here).
    let mut cut = header(3);
    cut.extend_from_slice(&[0x02, b'a', 0x00]);
    assert!(matches!(decompress(&cut, 100), Err(Error::Truncated { .. })));
    // Terminator before the size is reached.
    let mut short = header(3);
    short.extend_from_slice(&[0x02, b'a', 0x00, 0x00]);
    assert!(matches!(decompress(&short, 100), Err(Error::Short { produced: 1, size: 3 })));
    // More data than the header says.
    let mut over = header(1);
    over.extend_from_slice(&[0x00, b'a', b'b']);
    assert!(matches!(decompress(&over, 100), Err(Error::Overrun { .. })));
}

#[test]
fn decoder_overlap_and_trailing_bytes() {
    // A literal, then a distance-1 match of 16: a run of 17; bytes after the terminator are ignored
    // but reported through `end`.
    let mut c = header(17);
    c.extend_from_slice(&[0x06, b'q', 0x00, 0x0f, 0x00, 0x00, 0xaa, 0xbb]);
    assert_eq!(decompress(&c, 100).unwrap(), Decoded { data: vec![b'q'; 17], end: c.len() - 2 });
}
