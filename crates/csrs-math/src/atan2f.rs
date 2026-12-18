// SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! `atan2f` with the reference server's results (S4-R R7, review M4).
//!
//! The reference's glibc 2.36 i386 `atan2f` is x87 assembly (`sysdeps/i386/fpu/e_atan2f.S`: `fpatan` on the two
//! floats in extended precision, rounded once to `float`). Measured on 2^28 pairs it equals the double result rounded
//! once (`docs/math-functions.md`). So this computes `atan2` in double precision with only IEEE basic operations and
//! rounds once: a Rust translation of FreeBSD msun's `e_atan2.c` and `s_atan.c` (fdlibm), following the MIT-licensed
//! Rust `libm` crate 0.2.16's port (`licenses/rust-libm/LICENSE.txt`), with fdlibm's notice below. The
//! double result is within about one double ULP, so it rounds to the same float unless the true value lies within
//! about 2^-52 (relative) of a halfway point between two floats; the tests compare it with glibc i386 on more than
//! ten million pairs and the edge cases (`tests/atan2f.rs`).
//!
//! ```text
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//!
//! Developed at SunSoft, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ```

const ATANHI: [f64; 4] = [
    f64::from_bits(0x3FDDAC67_0561BB4F), // atan(0.5) hi
    f64::from_bits(0x3FE921FB_54442D18), // atan(1.0) hi
    f64::from_bits(0x3FEF730B_D281F69B), // atan(1.5) hi
    f64::from_bits(0x3FF921FB_54442D18), // atan(inf) hi
];
const ATANLO: [f64; 4] = [
    f64::from_bits(0x3C7A2B7F_222F65E2),
    f64::from_bits(0x3C81A626_33145C07),
    f64::from_bits(0x3C700788_7AF0CBBD),
    f64::from_bits(0x3C91A626_33145C07),
];
const AT: [f64; 11] = [
    f64::from_bits(0x3FD55555_5555550D),
    f64::from_bits(0xBFC99999_9998EBC4),
    f64::from_bits(0x3FC24924_920083FF),
    f64::from_bits(0xBFBC71C6_FE231671),
    f64::from_bits(0x3FB745CD_C54C206E),
    f64::from_bits(0xBFB3B0F2_AF749A6D),
    f64::from_bits(0x3FB10D66_A0D03D51),
    f64::from_bits(0xBFADDE2D_52DEFD9A),
    f64::from_bits(0x3FA97B4B_24760DEB),
    f64::from_bits(0xBFA2B444_2C6A6C2F),
    f64::from_bits(0x3F90AD3A_E322DA11),
];
const PI: f64 = f64::from_bits(0x400921FB_54442D18); // 3.141_592_653_589_793_116
const PI_LO: f64 = f64::from_bits(0x3CA1A626_33145C07); // 1.224_646_799_147_353_177_2e-16

fn abs(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & !(1 << 63))
}

/// `s_atan.c`.
fn atan(x: f64) -> f64 {
    let hx = (x.to_bits() >> 32) as u32;
    let sign = hx >> 31 != 0;
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x4410_0000 {
        // |x| >= 2^66, or NaN.
        if x.is_nan() {
            return x;
        }
        let z = ATANHI[3] + ATANLO[3];
        return if sign { -z } else { z };
    }
    let (t, id) = if ix < 0x3fdc_0000 {
        // |x| < 0.4375; below 2^-27, atan(x) rounds to x.
        if ix < 0x3e40_0000 {
            return x;
        }
        (x, None)
    } else {
        let a = abs(x);
        if ix < 0x3ff3_0000 {
            if ix < 0x3fe6_0000 {
                ((2.0 * a - 1.0) / (2.0 + a), Some(0))
            } else {
                ((a - 1.0) / (a + 1.0), Some(1))
            }
        } else if ix < 0x4003_8000 {
            ((a - 1.5) / (1.0 + 1.5 * a), Some(2))
        } else {
            (-1.0 / a, Some(3))
        }
    };
    let z = t * t;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    let Some(id) = id else { return t - t * (s1 + s2) };
    let z = ATANHI[id] - ((t * (s1 + s2) - ATANLO[id]) - t);
    if sign {
        -z
    } else {
        z
    }
}

/// `e_atan2.c`.
fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    let (bx, by) = (x.to_bits(), y.to_bits());
    let (hx, lx, hy, ly) = ((bx >> 32) as u32, bx as u32, (by >> 32) as u32, by as u32);
    if hx.wrapping_sub(0x3ff0_0000) | lx == 0 {
        return atan(y);
    }
    // 2 * sign(x) + sign(y).
    let m = ((hy >> 31) & 1) | ((hx >> 30) & 2);
    let (ix, iy) = (hx & 0x7fff_ffff, hy & 0x7fff_ffff);
    if iy | ly == 0 {
        return match m {
            0 | 1 => y,
            2 => PI,
            _ => -PI,
        };
    }
    if ix | lx == 0 {
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    if ix == 0x7ff0_0000 {
        return if iy == 0x7ff0_0000 {
            match m {
                0 => PI / 4.0,
                1 => -PI / 4.0,
                2 => 3.0 * PI / 4.0,
                _ => -3.0 * PI / 4.0,
            }
        } else {
            match m {
                0 => 0.0,
                1 => -0.0,
                2 => PI,
                _ => -PI,
            }
        };
    }
    // |y/x| > 2^64.
    if ix.wrapping_add(64 << 20) < iy || iy == 0x7ff0_0000 {
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    // |y/x| < 2^-64 with x < 0, else atan(|y/x|).
    let z = if m & 2 != 0 && iy.wrapping_add(64 << 20) < ix { 0.0 } else { atan(abs(y / x)) };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

/// `atan2f(y, x)`, as glibc 2.36's i386 `atan2f` answers: the double-precision `atan2` rounded once.
pub fn atan2f(y: f32, x: f32) -> f32 {
    atan2(f64::from(y), f64::from(x)) as f32
}
