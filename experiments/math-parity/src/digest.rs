// SPDX-License-Identifier: GPL-3.0-or-later
//! The chunk digest every driver computes (Rust here, C in `wasm/exhaust.c`, JavaScript in
//! `wasm/deployed.mjs`): two 32-bit word hashes over the output bit patterns, NaN canonicalised
//! (wasm does not specify NaN payloads). Equal digests over all chunks mean identical outputs.

pub const CHUNK_BITS: u32 = 24; // exhaustive runs: 256 chunks of 2^24 inputs
pub const CANON_NAN: u32 = 0x7fc0_0000;

#[inline(always)]
pub fn canon(o: u32) -> u32 {
    if o & 0x7fff_ffff > 0x7f80_0000 {
        CANON_NAN
    } else {
        o
    }
}

#[derive(Clone, Copy)]
pub struct Digest {
    h1: u32,
    h2: u32,
}

impl Default for Digest {
    fn default() -> Self {
        Digest { h1: 0x811c_9dc5, h2: 0x1234_5678 }
    }
}

impl Digest {
    #[inline(always)]
    pub fn push(&mut self, o: u32) {
        let o = canon(o);
        self.h1 = (self.h1 ^ o).wrapping_mul(0x0100_0193);
        self.h2 = self.h2.wrapping_add(o.wrapping_mul(0x85eb_ca77)).rotate_left(13).wrapping_mul(0x9e37_79b1);
    }
    pub fn parts(&self) -> (u32, u32) {
        (self.h1, self.h2)
    }
    pub fn hex(&self) -> String {
        format!("{:08x}{:08x}", self.h1, self.h2)
    }
}

/// Distance in units in the last place between two non-NaN floats (sign-magnitude to ordered).
pub fn ulp(a: u32, b: u32) -> u64 {
    fn ord(b: u32) -> i64 {
        if b >> 31 == 1 {
            -((b & 0x7fff_ffff) as i64)
        } else {
            b as i64
        }
    }
    (ord(a) - ord(b)).unsigned_abs()
}

pub fn is_nan(o: u32) -> bool {
    o & 0x7fff_ffff > 0x7f80_0000
}

/// Per-chunk comparison of one implementation against the anchor (Arm upstream, built in the
/// same environment): counts and a ULP histogram. Buckets: 1, 2, 3-15, 16-255, >=256; `nan` counts
/// outputs where exactly one side is NaN.
#[derive(Clone, Copy, Default)]
pub struct Cmp {
    pub n: u64,
    pub differ: u64,
    pub b: [u64; 5],
    pub nan: u64,
    pub max: u64,
}

impl Cmp {
    #[inline(always)]
    pub fn push(&mut self, anchor: u32, o: u32) -> bool {
        self.n += 1;
        let (a, o) = (canon(anchor), canon(o));
        if a == o {
            return false;
        }
        self.differ += 1;
        if is_nan(a) || is_nan(o) {
            self.nan += 1;
        } else {
            let u = ulp(a, o);
            self.max = self.max.max(u);
            let i = match u {
                1 => 0,
                2 => 1,
                3..=15 => 2,
                16..=255 => 3,
                _ => 4,
            };
            self.b[i] += 1;
        }
        true
    }
    pub fn tsv(&self) -> String {
        format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", self.n, self.differ, self.b[0], self.b[1], self.b[2], self.b[3], self.b[4], self.nan, self.max)
    }
}

/// Deterministic generator for the two-argument samples (same in C and JavaScript).
pub struct Gen(pub u32);
impl Gen {
    #[inline(always)]
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        let mut z = self.0;
        z = (z ^ (z >> 16)).wrapping_mul(0x85eb_ca6b);
        z = (z ^ (z >> 13)).wrapping_mul(0xc2b2_ae35);
        z ^ (z >> 16)
    }
    /// Uniform in [lo, hi) with 24 random bits, computed in f32 the same way in every language:
    /// (k * 2^-24) * (hi - lo) + lo, each step rounded to f32.
    #[inline(always)]
    pub fn uni(&mut self, lo: f32, hi: f32) -> f32 {
        let k = (self.next() >> 8) as f32 * (1.0 / 16_777_216.0);
        k * (hi - lo) + lo
    }
}

/// The i-th sample pair for a two-argument function, by class (i % 3):
/// 0: any bit patterns; 1: both in [-1024, 1024) (atan2f) or x in [0, 2), y in [-4, 4) (powf);
/// 2: both in [-1, 1) (atan2f) or x in [0.5, 1), y in [0, 1) (powf: the stamina formula's range).
#[inline(always)]
pub fn pair(g: &mut Gen, i: u64, pow: bool) -> (f32, f32) {
    match i % 3 {
        0 => (f32::from_bits(g.next()), f32::from_bits(g.next())),
        1 if pow => (g.uni(0.0, 2.0), g.uni(-4.0, 4.0)),
        1 => (g.uni(-1024.0, 1024.0), g.uni(-1024.0, 1024.0)),
        _ if pow => (g.uni(0.5, 1.0), g.uni(0.0, 1.0)),
        _ => (g.uni(-1.0, 1.0), g.uni(-1.0, 1.0)),
    }
}
