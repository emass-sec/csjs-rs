// SPDX-License-Identifier: GPL-3.0-or-later
//! The Rust implementations compiled to wasm32-unknown-unknown: the Arm port (`imp` 0) and the
//! `libm` crate (`imp` 1, what Rust's std uses on this target). Digests as in `math_parity::digest`;
//! driven by `run.mjs`. Returns the two 32-bit hashes packed into a u64 (h1 high).
use math_parity::digest::{pair, Digest, Gen, CHUNK_BITS};
use math_parity::port;

#[no_mangle]
pub extern "C" fn digest1(func: u32, imp: u32, chunk: u32) -> u64 {
    let mut d = Digest::default();
    let base = (chunk as u64) << CHUNK_BITS;
    for k in 0..(1u64 << CHUNK_BITS) {
        let x = f32::from_bits((base + k) as u32);
        let o = match (func, imp) {
            (0, 0) => port::sinf(x),
            (1, 0) => port::cosf(x),
            (2, 0) => port::sincosf(x).0,
            (3, 0) => port::sincosf(x).1,
            (0, _) => libm::sinf(x),
            (1, _) => libm::cosf(x),
            (2, _) => libm::sincosf(x).0,
            (3, _) => libm::sincosf(x).1,
            _ => libm::acosf(x),
        };
        d.push(o.to_bits());
    }
    let (a, b) = d.parts();
    (a as u64) << 32 | b as u64
}

#[no_mangle]
pub extern "C" fn digest2(func: u32, chunk: u32) -> u64 {
    let mut d = Digest::default();
    let mut g = Gen(0x5eed_0000 + func * 4096 + chunk);
    for k in 0..(1u64 << 22) {
        let (x, y) = pair(&mut g, k, func == 1);
        d.push(if func == 1 { libm::powf(x, y) } else { libm::atan2f(x, y) }.to_bits());
    }
    let (a, b) = d.parts();
    (a as u64) << 32 | b as u64
}
