// SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! S4-R R7 (review M4): `csrs_math::atan2f` against glibc 2.36 i386, the reference server's libm.
//!
//! - On i686 Linux, `f32::atan2` *is* glibc's `atan2f` (x87, `sysdeps/i386/fpu/e_atan2f.S`), so the i686 tests compare
//!   element by element: the edge cases and 2^17 pairs on every run, and 10,485,760 pairs (`--ignored`).
//! - On every target (x86_64, i686, wasm32: `scripts/test-math.sh`), a digest of `csrs_math::atan2f` over the same
//!   inputs must equal the digest of glibc i386's results, recorded below from the i686 run. So the three targets are
//!   compared with glibc i386, not only with each other.
//!
//! The inputs: every pair of the edge values (signed zeros, subnormals, the normal limits, ones, the largest finite,
//! infinities, NaN, and values the engine meets), then pairs from a fixed generator, alternately uniform over all bit
//! patterns and uniform over game coordinates (-8192 to 8192). NaN results compare as "some NaN", as in
//! `regression.rs`: wasm does not specify NaN payloads.

use csrs_math::atan2f;

const CANON_NAN: u32 = 0x7fc0_0000;
const FAST: usize = 1 << 17;
const FULL: usize = 10 * (1 << 20);

/// glibc 2.36 i386's digests over the edge pairs and the first [`FAST`] and [`FULL`] generated pairs (printed by
/// `glibc_digests` on i686: `cargo test -p csrs-math --target i686-unknown-linux-gnu --release --test atan2f -- --ignored --nocapture`).
const GLIBC_FAST: (u32, u32) = (1_536_800_561, 3_073_664_551);
const GLIBC_FULL: (u32, u32) = (3_966_459_943, 2_882_510_123);

fn canon(o: u32) -> u32 {
    if o & 0x7fff_ffff > 0x7f80_0000 {
        CANON_NAN
    } else {
        o
    }
}

/// Two 32-bit word hashes, as `regression.rs`.
struct Digest(u32, u32);

impl Digest {
    fn new() -> Self {
        Digest(0x811c_9dc5, 0x1234_5678)
    }
    fn push(&mut self, o: u32) {
        let o = canon(o);
        self.0 = (self.0 ^ o).wrapping_mul(0x0100_0193);
        self.1 = self.1.rotate_left(5) ^ o.wrapping_mul(0x9e37_79b1);
    }
}

fn edges() -> Vec<f32> {
    let mut v = vec![
        0.0,
        f32::from_bits(1),
        f32::from_bits(0x007f_ffff),
        f32::MIN_POSITIVE,
        1e-30,
        1e-7,
        0.5,
        1.0,
        1.000_000_1,
        2.0,
        3.0,
        16.0,
        250.0,
        4096.0,
        8192.0,
        1e20,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ];
    let neg: Vec<f32> = v.iter().map(|x| -x).collect();
    v.extend(neg);
    v
}

/// The `n` generated pairs after the edge pairs: splitmix64, alternately raw bits and game coordinates.
fn inputs(n: usize) -> impl Iterator<Item = (f32, f32)> {
    let e = edges();
    let edge_pairs: Vec<(f32, f32)> = e.iter().flat_map(|&y| e.iter().map(move |&x| (y, x))).collect();
    let mut s: u64 = 0x5eed_a7a2_f000_0001;
    let mut next = move || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let coord = |u: u32| (f64::from(u) / 4_294_967_296.0 * 16384.0 - 8192.0) as f32;
    let gen = (0..n).map(move |i| {
        let r = next();
        let (a, b) = ((r >> 32) as u32, r as u32);
        if i % 2 == 0 {
            (f32::from_bits(a), f32::from_bits(b))
        } else {
            (coord(a), coord(b))
        }
    });
    edge_pairs.into_iter().chain(gen)
}

fn digest(n: usize, f: impl Fn(f32, f32) -> f32) -> (u32, u32) {
    let mut d = Digest::new();
    for (y, x) in inputs(n) {
        d.push(f(y, x).to_bits());
    }
    (d.0, d.1)
}

#[test]
fn equals_glibc_i386_on_the_edges_and_2_17_pairs() {
    assert_eq!(digest(FAST, atan2f), GLIBC_FAST);
}

#[test]
#[ignore = "10,485,760 pairs: run with --release -- --ignored (scripts/test-math.sh with ALL=1)"]
fn equals_glibc_i386_on_ten_million_pairs() {
    assert_eq!(digest(FULL, atan2f), GLIBC_FULL);
}

#[test]
fn edge_values_are_the_ieee_ones() {
    use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    assert_eq!(atan2f(0.0, 1.0).to_bits(), 0.0f32.to_bits());
    assert_eq!(atan2f(-0.0, 1.0).to_bits(), (-0.0f32).to_bits());
    assert_eq!(atan2f(0.0, -1.0), PI);
    assert_eq!(atan2f(-0.0, -0.0), -PI);
    assert_eq!(atan2f(1.0, 0.0), FRAC_PI_2);
    assert_eq!(atan2f(f32::INFINITY, f32::INFINITY), FRAC_PI_4);
    assert_eq!(atan2f(-f32::INFINITY, -f32::INFINITY), -3.0 * FRAC_PI_4);
    assert!(atan2f(f32::NAN, 1.0).is_nan() && atan2f(1.0, f32::NAN).is_nan());
}

/// On the reference's own platform, element by element against glibc.
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod glibc {
    use super::*;

    fn mismatches(n: usize) -> (usize, Vec<String>) {
        let mut count = 0;
        let mut shown = Vec::new();
        for (y, x) in inputs(n) {
            let (ours, theirs) = (atan2f(y, x), y.atan2(x));
            if canon(ours.to_bits()) != canon(theirs.to_bits()) {
                count += 1;
                if shown.len() < 10 {
                    shown.push(format!("atan2f({y:e} [{:08x}], {x:e} [{:08x}]): ours {:08x}, glibc {:08x}", y.to_bits(), x.to_bits(), ours.to_bits(), theirs.to_bits()));
                }
            }
        }
        (count, shown)
    }

    #[test]
    fn element_by_element_on_the_edges_and_2_17_pairs() {
        let (n, shown) = mismatches(FAST);
        assert_eq!(n, 0, "{shown:#?}");
    }

    #[test]
    #[ignore = "10,485,760 pairs: run with --release -- --ignored"]
    fn element_by_element_on_ten_million_pairs() {
        let (n, shown) = mismatches(FULL);
        assert_eq!(n, 0, "{shown:#?}");
    }

    /// Prints glibc's digests, for [`GLIBC_FAST`] and [`GLIBC_FULL`].
    #[test]
    #[ignore = "prints the reference digests"]
    fn glibc_digests() {
        eprintln!("GLIBC_FAST = {:?}", digest(FAST, f32::atan2));
        eprintln!("GLIBC_FULL = {:?}", digest(FULL, f32::atan2));
    }
}
