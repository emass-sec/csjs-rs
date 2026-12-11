// SPDX-License-Identifier: GPL-3.0-or-later
//! A digest of everything `csrs_bsp::load` returns for a file, the same code built natively and for
//! wasm32-unknown-unknown. The digest is FNV-1a 64 over the `Debug` text of the result: every field, with floats
//! printed in their shortest round-trip form (so equal text means equal bits, except NaN payloads).
use std::fmt::Write;

use csrs_bsp::{LoadOptions, PlayerHulls};

/// ReGameDLL's player hulls (as in `csrs_bsp::testkit::CS_HULLS`).
const HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
};

struct Fnv(u64, u64);

impl Write for Fnv {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for &b in s.as_bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.1 += s.len() as u64;
        Ok(())
    }
}

/// (digest, length of the text hashed)
pub fn digest(file: &[u8]) -> (u64, u64) {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325, 0);
    let _ = match csrs_bsp::load(file, &LoadOptions { world: true, hulls: HULLS, entities: None }) {
        Ok(b) => write!(h, "{b:?}"),
        Err(e) => write!(h, "error {e:?}"),
    };
    (h.0, h.1)
}

/// For the wasm host: room for the file.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// For the wasm host: the digest of the `len` bytes at `ptr` (written by the host after `alloc`).
///
/// # Safety
/// `ptr` must come from `alloc(len)` and hold `len` initialised bytes.
#[no_mangle]
pub unsafe extern "C" fn digest_at(ptr: *const u8, len: usize) -> u64 {
    digest(std::slice::from_raw_parts(ptr, len)).0
}
