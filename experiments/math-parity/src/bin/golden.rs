// SPDX-License-Identifier: GPL-3.0-or-later
//! golden: the expected values of `crates/csrs-math/tests/regression.rs`, taken from glibc (the
//! server's libm), never from the port. Run it as i686 in the server image (glibc 2.36 32-bit).
//!
//!   golden edges            inputs at every branch and boundary of the algorithm, common view
//!                           angles, and the first stride inputs where the Rust `libm` crate (=
//!                           musl, the browser client's libm) differs: glibc's sinf and cosf bits
//!   golden stride           digests over the stride set (2^20 inputs spread over all 2^32)
//!   golden combine <tsv>    the whole-range digest per function, from an `exhaust` chunks.tsv
//!
//! Every mode also checks the port (`csrs-math`) and Arm's C against glibc and exits 1 on any
//! difference, so a golden value is only printed when all three agree.

use math_parity::digest::{canon, Digest};
use math_parity::native::eval1;

/// The stride set, shared with the regression test: input `i * 0x9E3779B1` for `i < 2^20`.
const STRIDE_N: u32 = 1 << 20;
const STRIDE_MUL: u32 = 0x9e37_79b1;

const IMPL_AOR: usize = 0;
const IMPL_GLIBC: usize = 1;
const IMPL_RLIBM: usize = 2;
const IMPL_PORT: usize = 3;

fn bits(func: usize, imp: usize, x: f32) -> u32 {
    eval1(func, imp, x).expect("implemented").to_bits()
}

/// glibc's outputs of sinf, cosf, sincosf (sin), sincosf (cos), after checking Arm's C and the port.
fn checked(x: f32, bad: &mut u32) -> [u32; 4] {
    let mut out = [0u32; 4];
    for (f, o) in out.iter_mut().enumerate() {
        let g = canon(bits(f, IMPL_GLIBC, x));
        for imp in [IMPL_AOR, IMPL_PORT] {
            if canon(bits(f, imp, x)) != g {
                eprintln!("MISMATCH func {f} impl {imp} input {:#010x}", x.to_bits());
                *bad += 1;
            }
        }
        *o = g;
    }
    out
}

fn edges() -> u32 {
    let mut inputs: Vec<u32> = vec![
        0x0000_0000, 0x8000_0000, 0x0000_0001, 0x007f_ffff, 0x0080_0000, // zero, subnormals
        0x3900_0000, 0x397f_ffff, 0x3980_0000, 0xb980_0000, // around the 2^-12 shortcut
        0x3f49_0fda, 0x3f49_0fdb, 0x3f49_0fdc, 0xbf49_0fdb, // around pi/4
        0x3f80_0000, 0x3fc9_0fdb, 0x4049_0fdb, 0x40c9_0fdb, 0xc049_0fdb, // 1, pi/2, pi, 2pi, -pi
        0x42ef_ffff, 0x42f0_0000, 0x42f0_0001, 0xc2f0_0000, // around 120: fast/large reduction
        0x47c3_5000, 0x5015_02f9, 0x7f7f_ffff, 0xff7f_ffff, // 1e5, 1e10, largest finite
        0x7f80_0000, 0xff80_0000, 0x7fc0_0000, // infinities, NaN
    ];
    // View angles as AngleVectors converts them: float(double(angle) * (M_PI * 2 / 360)).
    for a in [0.0f32, 45.0, 90.0, 135.0, 180.0, 270.0, 359.5, -90.0, 12.345, -179.99] {
        inputs.push((((a as f64) * (core::f64::consts::PI * 2.0 / 360.0)) as f32).to_bits());
    }
    // Where musl's algorithm (the browser client) differs from glibc's.
    let mut musl = 0;
    for i in 0..STRIDE_N {
        let x = f32::from_bits(i.wrapping_mul(STRIDE_MUL));
        if (0..4).any(|f| canon(bits(f, IMPL_RLIBM, x)) != canon(bits(f, IMPL_GLIBC, x))) {
            inputs.push(x.to_bits());
            musl += 1;
            if musl == 16 {
                break;
            }
        }
    }
    let mut bad = 0;
    println!("/// (input, sinf, cosf) bits from glibc 2.36 i386; sincosf must give the same pair.");
    println!("const EDGES: [(u32, u32, u32); {}] = [", inputs.len());
    for x in inputs {
        let o = checked(f32::from_bits(x), &mut bad);
        if o[0] != o[2] || o[1] != o[3] {
            eprintln!("glibc sincosf differs from sinf/cosf at {x:#010x}");
            bad += 1;
        }
        println!("    ({x:#010x}, {:#010x}, {:#010x}),", o[0], o[1]);
    }
    println!("];");
    bad
}

fn stride() -> u32 {
    let mut bad = 0;
    let mut d = [Digest::default(); 4];
    for i in 0..STRIDE_N {
        let o = checked(f32::from_bits(i.wrapping_mul(STRIDE_MUL)), &mut bad);
        for f in 0..4 {
            d[f].push(o[f]);
        }
    }
    println!("/// Digests over the stride set (sinf, cosf, sincosf sin, sincosf cos), from glibc 2.36 i386.");
    println!("const STRIDE: [u64; 4] = [{}];", d.map(|x| format!("0x{}", x.hex())).join(", "));
    bad
}

/// Whole-range digest: the chunk digests (h1, h2), in chunk order, pushed into one digest.
fn combine(path: &str) -> u32 {
    let text = std::fs::read_to_string(path).expect("read chunks.tsv");
    let funcs = ["sinf", "cosf", "sincosf.sin", "sincosf.cos"];
    let mut out = Vec::new();
    let mut bad = 0;
    for func in funcs {
        let mut per_impl = Vec::new();
        for imp in ["glibc", "aor", "port"] {
            let mut rows: Vec<(u32, u64)> = text
                .lines()
                .map(|l| l.split('\t').collect::<Vec<_>>())
                .filter(|c| c.len() > 4 && c[1] == func && c[2] == imp)
                .map(|c| (c[3].parse().unwrap(), u64::from_str_radix(c[4], 16).unwrap()))
                .collect();
            rows.sort();
            assert!(rows.len() == 256 && rows.iter().enumerate().all(|(i, r)| r.0 == i as u32), "{func} {imp}: need chunks 0..256");
            let mut d = Digest::default();
            for (_, h) in rows {
                d.push((h >> 32) as u32);
                d.push(h as u32);
            }
            per_impl.push(d.hex());
        }
        if per_impl.iter().any(|h| *h != per_impl[0]) {
            eprintln!("{func}: glibc, aor, port differ: {per_impl:?}");
            bad += 1;
        }
        out.push(format!("0x{}", per_impl[0]));
    }
    println!("/// Whole-range digests (all 2^32 inputs; chunk digests of 2^24 inputs combined in order), from glibc 2.36 i386.");
    println!("const ALL: [u64; 4] = [{}];", out.join(", "));
    bad
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bad = match args.get(1).map(String::as_str) {
        Some("edges") => edges(),
        Some("stride") => stride(),
        Some("combine") => combine(args.get(2).expect("chunks.tsv")),
        _ => {
            eprintln!("usage: golden edges | stride | combine <chunks.tsv>");
            2
        }
    };
    std::process::exit(if bad == 0 { 0 } else { 1 });
}
