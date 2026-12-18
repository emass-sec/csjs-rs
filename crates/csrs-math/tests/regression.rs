// SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! Regression tests against glibc 2.36 i386 (the reference server's libm). Every expected value
//! below was produced from glibc, not from this crate, by `experiments/math-parity`'s `golden`
//! tool in the server image, which also checks Arm's C and this crate against glibc:
//!
//!   golden edges | golden stride | golden combine target/s2/math/e1-i686/chunks.tsv
//!
//! - `edges` and `stride` are fast and run on every `cargo test`, on every target
//!   (`scripts/test-math.sh`: x86_64, i686, wasm32).
//! - `all_inputs` covers all 2^32 inputs and is ignored by default
//!   (`cargo test --release -p csrs-math -- --ignored`, a few minutes natively).
//!
//! NaN results are compared as "some NaN": wasm does not specify NaN payloads.

use csrs_math::{cosf, sincosf, sinf};

const CANON_NAN: u32 = 0x7fc0_0000;
const STRIDE_N: u32 = 1 << 20;
const STRIDE_MUL: u32 = 0x9e37_79b1;
const CHUNK_BITS: u32 = 24;

fn canon(o: u32) -> u32 {
    if o & 0x7fff_ffff > 0x7f80_0000 {
        CANON_NAN
    } else {
        o
    }
}

/// The math-parity digest (`experiments/math-parity/src/digest.rs`): two 32-bit word hashes.
#[derive(Clone, Copy)]
struct Digest(u32, u32);

impl Digest {
    fn new() -> Self {
        Digest(0x811c_9dc5, 0x1234_5678)
    }
    fn push(&mut self, o: u32) {
        let o = canon(o);
        self.0 = (self.0 ^ o).wrapping_mul(0x0100_0193);
        self.1 = self.1.wrapping_add(o.wrapping_mul(0x85eb_ca77)).rotate_left(13).wrapping_mul(0x9e37_79b1);
    }
    fn get(&self) -> u64 {
        (self.0 as u64) << 32 | self.1 as u64
    }
}

/// sinf, cosf, sincosf (sin), sincosf (cos).
fn outputs(x: f32) -> [u32; 4] {
    let (s, c) = sincosf(x);
    [sinf(x).to_bits(), cosf(x).to_bits(), s.to_bits(), c.to_bits()]
}

/// (input, sinf, cosf) bits from glibc 2.36 i386; sincosf must give the same pair.
const EDGES: [(u32, u32, u32); 55] = [
    (0x00000000, 0x00000000, 0x3f800000),
    (0x80000000, 0x80000000, 0x3f800000),
    (0x00000001, 0x00000001, 0x3f800000),
    (0x007fffff, 0x007fffff, 0x3f800000),
    (0x00800000, 0x00800000, 0x3f800000),
    (0x39000000, 0x39000000, 0x3f800000),
    (0x397fffff, 0x397fffff, 0x3f800000),
    (0x39800000, 0x39800000, 0x3f800000),
    (0xb9800000, 0xb9800000, 0x3f800000),
    (0x3f490fda, 0x3f3504f3, 0x3f3504f4),
    (0x3f490fdb, 0x3f3504f3, 0x3f3504f3),
    (0x3f490fdc, 0x3f3504f4, 0x3f3504f2),
    (0xbf490fdb, 0xbf3504f3, 0x3f3504f3),
    (0x3f800000, 0x3f576aa4, 0x3f0a5140),
    (0x3fc90fdb, 0x3f800000, 0xb33bbd2e),
    (0x40490fdb, 0xb3bbbd2e, 0xbf800000),
    (0x40c90fdb, 0x343bbd2e, 0x3f800000),
    (0xc0490fdb, 0x33bbbd2e, 0xbf800000),
    (0x42efffff, 0x3f14a287, 0x3f506e74),
    (0x42f00000, 0x3f14a2ef, 0x3f506e2a),
    (0x42f00001, 0x3f14a357, 0x3f506de0),
    (0xc2f00000, 0xbf14a2ef, 0x3f506e2a),
    (0x47c35000, 0x3d126d55, 0xbf7fd61c),
    (0x501502f9, 0xbef99a64, 0x3f5f84c5),
    (0x7f7fffff, 0xbf0599b3, 0x3f5a5f96),
    (0xff7fffff, 0x3f0599b3, 0x3f5a5f96),
    (0x7f800000, 0x7fc00000, 0x7fc00000),
    (0xff800000, 0x7fc00000, 0x7fc00000),
    (0x7fc00000, 0x7fc00000, 0x7fc00000),
    (0x00000000, 0x00000000, 0x3f800000),
    (0x3f490fdb, 0x3f3504f3, 0x3f3504f3),
    (0x3fc90fdb, 0x3f800000, 0xb33bbd2e),
    (0x4016cbe4, 0x3f3504f3, 0xbf3504f3),
    (0x40490fdb, 0xb3bbbd2e, 0xbf800000),
    (0x4096cbe4, 0xbf800000, 0x324cde2e),
    (0x40c8c85e, 0xbc0ef8cd, 0x3f7ffd81),
    (0xbfc90fdb, 0xbf800000, 0xb33bbd2e),
    (0x3e5ca1c8, 0x3e5aedc8, 0x3f7a14ad),
    (0xc0490cff, 0xb936e888, 0xbf800000),
    (0x75fd7f5b, 0xbf625ff0, 0xbeef15e5),
    (0xf6e107ac, 0xbf7ba956, 0xbe3bb933),
    (0x5694b302, 0xbf3c6294, 0x3f2d5745),
    (0x54fd9a22, 0x3f6754e6, 0xbedb496b),
    (0x6f712419, 0x3f78aecc, 0x3e731360),
    (0xe63a2fe4, 0xbf759b45, 0x3e906881),
    (0x67e944a5, 0x3eec5858, 0xbf6317d1),
    (0xcd0ff476, 0xbef5f14c, 0xbf6087e0),
    (0x5aee60b6, 0x3f1e58ec, 0x3f4926e8),
    (0xee3fd171, 0xbf1f633f, 0x3f485423),
    (0xc15e5f10, 0xbf78b9cc, 0x3e725f0b),
    (0xfdcd5272, 0x3f355334, 0xbf34b690),
    (0x4456c25a, 0xbf7b72da, 0xbe403b89),
    (0x4d27f057, 0x3f616823, 0x3ef2b756),
    (0x66cfedde, 0xbefddd18, 0xbf5e50d8),
    (0xd75a68be, 0xbf094406, 0xbf581696),
];

/// Digests over the stride set (sinf, cosf, sincosf sin, sincosf cos), from glibc 2.36 i386.
const STRIDE: [u64; 4] = [0xc521f3aca11ce408, 0x677d409d6aacdd37, 0xc521f3aca11ce408, 0x677d409d6aacdd37];

/// Whole-range digests (all 2^32 inputs; chunk digests of 2^24 inputs combined in order), from glibc 2.36 i386.
const ALL: [u64; 4] = [0x49d1c60676cd4d8f, 0xfb6e68090378abb1, 0x49d1c60676cd4d8f, 0xfb6e68090378abb1];

#[test]
fn edges() {
    let mut bad = Vec::new();
    for (x, s, c) in EDGES {
        let o = outputs(f32::from_bits(x)).map(canon);
        if o != [s, c, s, c].map(canon) {
            bad.push(format!("{x:#010x}: got {o:08x?}, glibc {s:#010x} {c:#010x}"));
        }
    }
    assert!(bad.is_empty(), "{} of {} edge inputs differ from glibc:\n{}", bad.len(), EDGES.len(), bad.join("\n"));
}

#[test]
fn stride() {
    let mut d = [Digest::new(); 4];
    for i in 0..STRIDE_N {
        let o = outputs(f32::from_bits(i.wrapping_mul(STRIDE_MUL)));
        for f in 0..4 {
            d[f].push(o[f]);
        }
    }
    assert_eq!(d.map(|x| x.get()), STRIDE, "stride-set digests differ from glibc's (sinf, cosf, sincosf sin, cos)");
}

fn chunk(c: u32) -> [(u32, u32); 4] {
    let mut d = [Digest::new(); 4];
    for i in 0..1u32 << CHUNK_BITS {
        let o = outputs(f32::from_bits(c << CHUNK_BITS | i));
        for f in 0..4 {
            d[f].push(o[f]);
        }
    }
    d.map(|x| (x.0, x.1))
}

#[test]
#[ignore = "all 2^32 inputs: run with --release -- --ignored"]
fn all_inputs() {
    let chunks = 1u32 << (32 - CHUNK_BITS);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()) as u32;
    let mut per_chunk = vec![[(0u32, 0u32); 4]; chunks as usize];
    if threads > 1 {
        // One (chunk, per-function (mismatches, max ulp)) list per thread.
        type Part = Vec<(u32, [(u32, u32); 4])>;
        let parts: Vec<Part> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads).map(|t| s.spawn(move || (t..chunks).step_by(threads as usize).map(|c| (c, chunk(c))).collect())).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (c, d) in parts.into_iter().flatten() {
            per_chunk[c as usize] = d;
        }
    } else {
        for c in 0..chunks {
            per_chunk[c as usize] = chunk(c);
        }
    }
    let mut all = [Digest::new(); 4];
    for d in &per_chunk {
        for f in 0..4 {
            all[f].push(d[f].0);
            all[f].push(d[f].1);
        }
    }
    assert_eq!(all.map(|x| x.get()), ALL, "whole-range digests differ from glibc's (sinf, cosf, sincosf sin, cos)");
}
