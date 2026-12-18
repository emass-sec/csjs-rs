// SPDX-License-Identifier: GPL-3.0-or-later
//! Compares the C library's single-precision trigonometry (the functions the movement code calls:
//! glibc `sincosf`, `sinf`, `cosf`) with the `libm` crate (the musl port Rust uses on wasm32) for
//! every `f32` in a range, bit for bit. Run it as a 32-bit binary in the server image, so the C
//! library is the one the server loads. Usage: libm-parity [max_abs] [threads]
use std::sync::atomic::{AtomicU64, Ordering};

extern "C" {
    fn sincosf(x: f32, s: *mut f32, c: *mut f32);
    fn sinf(x: f32) -> f32;
    fn cosf(x: f32) -> f32;
    fn sin(x: f64) -> f64;
    fn cos(x: f64) -> f64;
}

fn same(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let max: f32 = args.get(1).map(|s| s.parse().unwrap()).unwrap_or(7.0);
    let threads: u32 = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(4);
    let top = max.to_bits(); // every non-negative f32 up to max, and its negative
    let counters: [AtomicU64; 10] = Default::default(); // tested, sincosf vs sinf/cosf, sin vs libm, cos vs libm, max ulp sin, max ulp cos,
    // glibc sin not the rounded double, libm sin not, glibc cos not, libm cos not
    let first = std::sync::Mutex::new(Vec::<String>::new());
    std::thread::scope(|sc| {
        for t in 0..threads {
            let (counters, first) = (&counters, &first);
            sc.spawn(move || {
                let mut n = [0u64; 8];
                let (mut us, mut uc) = (0u64, 0u64);
                let mut bits = t;
                while bits <= top {
                    for x in [f32::from_bits(bits), -f32::from_bits(bits)] {
                        let (mut s, mut c) = (0.0f32, 0.0f32);
                        unsafe { sincosf(x, &mut s, &mut c) };
                        let (s1, c1) = unsafe { (sinf(x), cosf(x)) };
                        let (s2, c2) = (libm::sinf(x), libm::cosf(x));
                        n[0] += 1;
                        // Reference: glibc's double sin/cos rounded to f32. Nearly always the correctly rounded
                        // f32 (double rounding can miss in rare cases), so a tiebreaker, not a proof.
                        let (sr, cr) = unsafe { (sin(x as f64) as f32, cos(x as f64) as f32) };
                        if !same(s, sr) { n[4] += 1; }
                        if !same(s2, sr) { n[5] += 1; }
                        if !same(c, cr) { n[6] += 1; }
                        if !same(c2, cr) { n[7] += 1; }
                        if !same(s, s1) || !same(c, c1) {
                            n[1] += 1;
                        }
                        if !same(s, s2) {
                            n[2] += 1;
                            us = us.max((s.to_bits() as i64 - s2.to_bits() as i64).unsigned_abs());
                        }
                        if !same(c, c2) {
                            n[3] += 1;
                            uc = uc.max((c.to_bits() as i64 - c2.to_bits() as i64).unsigned_abs());
                        }
                        if (!same(s, s2) || !same(c, c2)) && first.lock().unwrap().len() < 10 {
                            first.lock().unwrap().push(format!("x={x:e} ({:#010x}): glibc sin {:#010x} cos {:#010x}, libm sin {:#010x} cos {:#010x}", x.to_bits(), s.to_bits(), c.to_bits(), s2.to_bits(), c2.to_bits()));
                        }
                    }
                    bits += threads;
                }
                for i in 0..4 {
                    counters[i].fetch_add(n[i], Ordering::Relaxed);
                }
                for i in 4..8 {
                    counters[i + 2].fetch_add(n[i], Ordering::Relaxed);
                }
                counters[4].fetch_max(us, Ordering::Relaxed);
                counters[5].fetch_max(uc, Ordering::Relaxed);
            });
        }
    });
    let c: Vec<u64> = counters.iter().map(|a| a.load(Ordering::Relaxed)).collect();
    println!("target: {} bits, range |x| <= {max}", usize::BITS);
    println!("inputs tested: {} (zeros counted twice)", c[0]);
    println!("glibc sincosf differs from glibc sinf/cosf: {}", c[1]);
    println!("glibc sinf vs libm::sinf: {} differ, max {} ulp", c[2], c[4]);
    println!("glibc cosf vs libm::cosf: {} differ, max {} ulp", c[3], c[5]);
    println!("differ from the rounded double: glibc sinf {}, libm sinf {}, glibc cosf {}, libm cosf {}", c[6], c[7], c[8], c[9]);
    for l in first.into_inner().unwrap() {
        println!("  {l}");
    }
}
