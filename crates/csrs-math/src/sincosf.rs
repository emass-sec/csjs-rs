// SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! Single-precision sine and cosine, translated into Rust from Arm optimized-routines:
//! `math/scalar/ha/sinf.c`, `math/scalar/ha/cosf.c`, `math/scalar/ha/sincosf.c`,
//! `math/scalar/sincosf.h` and `math/scalar/sincosf_data.c` at commit
//! 414526d7a12976a70f882082ed25d8c8752fea35 (2026-12-04),
//! <https://github.com/ARM-software/optimized-routines>.
//!
//! Copyright (c) 2018-2026, Arm Limited.
//! SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! (licence texts: `LICENSE` in this crate, copied unchanged from upstream).
//!
//! The configuration is the one the C code is compiled with on x86 and wasm, which is also
//! glibc 2.36's: `TOINT_INTRINSICS` 0 (the quadrant comes from a scaled float-to-int
//! conversion), no fused multiply-add, evaluation in `f64` rounded once to `f32`. The C code's
//! floating-point exception and errno side effects (`force_eval_float`, `__math_invalidf`) do
//! not change any returned value and are left out. Every operation below is an IEEE 754 basic
//! operation or an exact conversion, so the results do not depend on the target.

struct SinCos {
    sign: [f64; 4],
    hpi_inv: f64,
    hpi: f64,
    c0: f64,
    c1: f64,
    c2: f64,
    c3: f64,
    c4: f64,
    s1: f64,
    s2: f64,
    s3: f64,
}

const fn d(bits: u64) -> f64 {
    f64::from_bits(bits)
}

/// `__sincosf_table` with `TOINT_INTRINSICS` 0; the second entry negates the cosine polynomial.
const TABLE: [SinCos; 2] = [
    SinCos {
        sign: [1.0, -1.0, -1.0, 1.0],
        hpi_inv: d(0x41645f306dc9c883), // 0x1.45F306DC9C883p+23
        hpi: d(0x3ff921fb54442d18),     // 0x1.921FB54442D18p0
        c0: 1.0,
        c1: d(0xbfdffffffd0c621c),
        c2: d(0x3fa55553e1068f19),
        c3: d(0xbf56c087e89a359d),
        c4: d(0x3ef99343027bf8c3),
        s1: d(0xbfc555545995a603),
        s2: d(0x3f81107605230bc4),
        s3: d(0xbf2994eb3774cf24),
    },
    SinCos {
        sign: [1.0, -1.0, -1.0, 1.0],
        hpi_inv: d(0x41645f306dc9c883),
        hpi: d(0x3ff921fb54442d18),
        c0: -1.0,
        c1: d(0x3fdffffffd0c621c),
        c2: d(0xbfa55553e1068f19),
        c3: d(0x3f56c087e89a359d),
        c4: d(0xbef99343027bf8c3),
        s1: d(0xbfc555545995a603),
        s2: d(0x3f81107605230bc4),
        s3: d(0xbf2994eb3774cf24),
    },
];

/// 4/PI to 192 bits, 8 new bits per entry (`__inv_pio4`).
const INV_PIO4: [u32; 24] = [
    0xa2, 0xa2f9, 0xa2f983, 0xa2f9836e, 0xf9836e4e, 0x836e4e44, 0x6e4e4415, 0x4e441529, 0x441529fc, 0x1529fc27,
    0x29fc2757, 0xfc2757d1, 0x2757d1f5, 0x57d1f534, 0xd1f534dd, 0xf534ddc0, 0x34ddc0db, 0xddc0db62, 0xc0db6295,
    0xdb629599, 0x6295993c, 0x95993c43, 0x993c4390, 0x3c439041,
];

const PI63: f64 = d(0x3c1921fb54442d18); // 2*PI * 2^-64
const PIO4F_TOP: u32 = abstop12_bits(0x3f490fdb); // 0x1.921FB6p-1f
const TINY_TOP: u32 = abstop12_bits(0x39800000); // 0x1p-12f
const LARGE_TOP: u32 = abstop12_bits(0x42f00000); // 120.0f
const INF_TOP: u32 = abstop12_bits(0x7f800000);

const fn abstop12_bits(b: u32) -> u32 {
    (b >> 20) & 0x7ff
}

#[inline(always)]
fn abstop12(x: f32) -> u32 {
    abstop12_bits(x.to_bits())
}

#[inline(always)]
fn sincosf_poly(x: f64, x2: f64, p: &SinCos, n: i32) -> (f32, f32) {
    let x4 = x2 * x2;
    let x3 = x2 * x;
    let c2 = p.c3 + x2 * p.c4;
    let s1 = p.s2 + x2 * p.s3;
    let c1 = p.c0 + x2 * p.c1;
    let x5 = x3 * x2;
    let x6 = x4 * x2;
    let s = x + x3 * p.s1;
    let c = c1 + x4 * p.c2;
    let a = (s + x5 * s1) as f32;
    let b = (c + x6 * c2) as f32;
    // Odd quadrants swap sine and cosine.
    if n & 1 != 0 {
        (b, a)
    } else {
        (a, b)
    }
}

#[inline(always)]
fn sinf_poly(x: f64, x2: f64, p: &SinCos, n: i32) -> f32 {
    if n & 1 == 0 {
        let x3 = x * x2;
        let s1 = p.s2 + x2 * p.s3;
        let x7 = x3 * x2;
        let s = x + x3 * p.s1;
        (s + x7 * s1) as f32
    } else {
        let x4 = x2 * x2;
        let c2 = p.c3 + x2 * p.c4;
        let c1 = p.c0 + x2 * p.c1;
        let x6 = x4 * x2;
        let c = c1 + x4 * p.c2;
        (c + x6 * c2) as f32
    }
}

/// |x| < 120: one multiply-subtract with a scaled float-to-int quadrant (`TOINT_INTRINSICS` 0).
#[inline(always)]
fn reduce_fast(x: f64, p: &SinCos) -> (f64, i32) {
    let r = x * p.hpi_inv;
    // C: ((int32_t) r + 0x800000) >> 24; r is below 2^31 in magnitude here, so `as` truncates
    // exactly like the C conversion, and >> on i32 is arithmetic in both languages.
    let n = ((r as i32).wrapping_add(0x800000)) >> 24;
    (x - n as f64 * p.hpi, n)
}

/// |x| >= 120: exact fixed-point reduction against 192 bits of 4/PI.
#[inline(always)]
fn reduce_large(xi: u32) -> (f64, i32) {
    let k = ((xi >> 26) & 15) as usize;
    let shift = (xi >> 23) & 7;
    let xi = ((xi & 0xffffff) | 0x800000) << shift;
    let mut res0 = xi.wrapping_mul(INV_PIO4[k]) as u64; // 32-bit product in C
    let res1 = xi as u64 * INV_PIO4[k + 4] as u64;
    let res2 = xi as u64 * INV_PIO4[k + 8] as u64;
    res0 = (res2 >> 32) | (res0 << 32);
    res0 = res0.wrapping_add(res1);
    let n = res0.wrapping_add(1u64 << 61) >> 62;
    res0 = res0.wrapping_sub(n << 62);
    ((res0 as i64) as f64 * PI63, n as i32)
}

/// Single-precision sine (`sinf`).
#[inline]
// `y - y` for an infinite or NaN `y` is upstream's way to return NaN and raise the invalid exception.
#[allow(clippy::eq_op)]
pub fn sinf(y: f32) -> f32 {
    let x = y as f64;
    let p = &TABLE[0];
    let top = abstop12(y);
    if top < PIO4F_TOP {
        let s = x * x;
        if top < TINY_TOP {
            return y;
        }
        sinf_poly(x, s, p, 0)
    } else if top < LARGE_TOP {
        let (x, n) = reduce_fast(x, p);
        let s = p.sign[(n & 3) as usize];
        let p = if n & 2 != 0 { &TABLE[1] } else { p };
        sinf_poly(x * s, x * x, p, n)
    } else if top < INF_TOP {
        let xi = y.to_bits();
        let sign = (xi >> 31) as i32;
        let (x, n) = reduce_large(xi);
        let s = p.sign[((n + sign) & 3) as usize];
        let p = if (n + sign) & 2 != 0 { &TABLE[1] } else { p };
        sinf_poly(x * s, x * x, p, n)
    } else {
        (y - y) / (y - y)
    }
}

/// Single-precision cosine (`cosf`).
#[inline]
// `y - y` for an infinite or NaN `y` is upstream's way to return NaN and raise the invalid exception.
#[allow(clippy::eq_op)]
pub fn cosf(y: f32) -> f32 {
    let x = y as f64;
    let p = &TABLE[0];
    let top = abstop12(y);
    if top < PIO4F_TOP {
        let x2 = x * x;
        if top < TINY_TOP {
            return 1.0;
        }
        sinf_poly(x, x2, p, 1)
    } else if top < LARGE_TOP {
        let (x, n) = reduce_fast(x, p);
        let s = p.sign[(n & 3) as usize];
        let p = if n & 2 != 0 { &TABLE[1] } else { p };
        sinf_poly(x * s, x * x, p, n ^ 1)
    } else if top < INF_TOP {
        let xi = y.to_bits();
        let sign = (xi >> 31) as i32;
        let (x, n) = reduce_large(xi);
        let s = p.sign[((n + sign) & 3) as usize];
        let p = if (n + sign) & 2 != 0 { &TABLE[1] } else { p };
        sinf_poly(x * s, x * x, p, n ^ 1)
    } else {
        (y - y) / (y - y)
    }
}

/// Sine and cosine together, `(sin, cos)`, like the C `sincosf (y, &s, &c)`. Both results are
/// identical to `sinf(y)` and `cosf(y)`.
#[inline]
// `y - y` for an infinite or NaN `y` is upstream's way to return NaN and raise the invalid exception.
#[allow(clippy::eq_op)]
pub fn sincosf(y: f32) -> (f32, f32) {
    let x = y as f64;
    let p = &TABLE[0];
    let top = abstop12(y);
    if top < PIO4F_TOP {
        let x2 = x * x;
        if top < TINY_TOP {
            return (y, 1.0);
        }
        sincosf_poly(x, x2, p, 0)
    } else if top < LARGE_TOP {
        let (x, n) = reduce_fast(x, p);
        let s = p.sign[(n & 3) as usize];
        let p = if n & 2 != 0 { &TABLE[1] } else { p };
        sincosf_poly(x * s, x * x, p, n)
    } else if top < INF_TOP {
        let xi = y.to_bits();
        let sign = (xi >> 31) as i32;
        let (x, n) = reduce_large(xi);
        let s = p.sign[((n + sign) & 3) as usize];
        let p = if (n + sign) & 2 != 0 { &TABLE[1] } else { p };
        sincosf_poly(x * s, x * x, p, n)
    } else {
        let r = y - y;
        (r, r)
    }
}
