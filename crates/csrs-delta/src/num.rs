// SPDX-License-Identifier: GPL-3.0-or-later
//! The C arithmetic the delta code relies on, made explicit.
//!
//! `net_encode.c` mixes `int`, `unsigned int`, `float` and `double` freely (`iValue *= multiplier`
//! with an unsigned `iValue`, for example). Rust has no implicit conversions, so each one is a
//! function here. The baseline is the SSE2 reference build (D14): IEEE single and double precision,
//! every operation rounded to its type. Conversions to integers follow the x86 instructions GCC 12
//! emits for `-m32 -msse2 -mfpmath=sse`, measured in `csrs-ref-build` (session 13,
//! `docs/s3-results.md`, task 4), because C leaves out-of-range conversions undefined:
//! - `(int)x`: truncation; NaN and out-of-range give `i32::MIN` (`cvttss2si`/`cvttsd2si`).
//! - `(unsigned)x` from a float: below 2^31 as `(int)x` reinterpreted (so -3.5 gives 4294967293
//!   and NaN gives 2^31); from 2^31 on, `(int)(x - 2^31) ^ 2^31` (so 2^32 and above give 0).
//!
//! The reference server is the x87 build. It keeps intermediates in extended precision, so it can
//! differ from these rules for integer fields with a multiplier and values that are negative or
//! above 2^24. Those cases are diagnostics, not the baseline, as in S2.

/// `(int)f` for a float, as `cvttss2si`.
pub fn f32_to_i32(f: f32) -> i32 {
    if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 {
        i32::MIN
    } else {
        f as i32
    }
}

/// `(int)d` for a double, as `cvttsd2si`.
pub fn f64_to_i32(d: f64) -> i32 {
    if d.is_nan() || d >= 2147483648.0 || d <= -2147483649.0 {
        i32::MIN
    } else {
        d as i32
    }
}

/// `(unsigned int)f` for a float, as GCC lowers it for `-m32` with SSE2 math.
pub fn f32_to_u32(f: f32) -> u32 {
    if f >= 2147483648.0 {
        (f32_to_i32(f - 2147483648.0) as u32) ^ 0x8000_0000
    } else {
        f32_to_i32(f) as u32
    }
}

/// `Q_equal( a, b )` with float operands: `a >= b - 0.001f && a <= b + 0.001f`, in float.
pub fn q_equal_f32(a: f32, b: f32) -> bool {
    a >= b - 0.001f32 && a <= b + 0.001f32
}

/// `Q_equal( a, 1.0 )` with a float `a` and a double `1.0`: the comparison happens in double,
/// with the float epsilon widened.
pub fn q_equal_1_f64(a: f32) -> bool {
    let (a, e) = (a as f64, 0.001f32 as f64);
    a >= 1.0 - e && a <= 1.0 + e
}

/// `Q_rint( x )` for a double: `x < 0.0f ? (int)(x - 0.5f) : (int)(x + 0.5f)`, in double.
pub fn q_rint_f64(x: f64) -> i32 {
    if x < 0.0 {
        f64_to_i32(x - 0.5)
    } else {
        f64_to_i32(x + 0.5)
    }
}

/// `Q_rint( x )` for a float: the same in float.
pub fn q_rint_f32(x: f32) -> i32 {
    if x < 0.0 {
        f32_to_i32(x - 0.5)
    } else {
        f32_to_i32(x + 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The conversions measured with GCC 12 `-m32 -msse2 -mfpmath=sse` (session 13).
    #[test]
    fn conversions_match_the_measured_sse2_build() {
        let cases: [(f32, u32, i32); 14] = [
            (-3.5, 4294967293, -3),
            (-1.0, 4294967295, -1),
            (-0.5, 0, 0),
            (0.5, 0, 0),
            (2147483520.0, 2147483520, 2147483520),
            (2147483648.0, 2147483648, i32::MIN),
            (3e9, 3000000000, i32::MIN),
            (4294967040.0, 4294967040, i32::MIN),
            (4294967296.0, 0, i32::MIN),
            (5e11, 0, i32::MIN),
            (-3e9, 2147483648, i32::MIN),
            (f32::INFINITY, 0, i32::MIN),
            (f32::NEG_INFINITY, 2147483648, i32::MIN),
            (f32::NAN, 2147483648, i32::MIN),
        ];
        for (f, u, i) in cases {
            assert_eq!((f32_to_u32(f), f32_to_i32(f), f64_to_i32(f as f64)), (u, i, i), "{f}");
        }
        // `v *= m` with an unsigned v: the value is rounded to float first.
        let mulu = |v: u32, m: f32| f32_to_u32(v as f32 * m);
        let divu = |v: u32, m: f32| f32_to_u32(v as f32 / m);
        assert_eq!((mulu(4294967293, 128.0), divu(4294967293, 128.0)), (0, 33554432));
        assert_eq!((mulu(16777217, 3.0), divu(4294967293, 3.0)), (50331648, 1431655808));
        assert_eq!((mulu(16777217, 128.0), divu(2147483648, 3.0)), (2147483648, 715827904));
        let muli = |v: i32, m: f32| f32_to_i32(v as f32 * m);
        assert_eq!((muli(-3, 128.0), muli(16777217, 100.0), muli(i32::MAX, 3.0)), (-384, 1677721600, i32::MIN));
    }

    #[test]
    fn rint_and_equal() {
        assert_eq!((q_rint_f64(2.5), q_rint_f64(-2.5), q_rint_f64(-0.4), q_rint_f64(0.49)), (3, -3, 0, 0));
        assert_eq!((q_rint_f32(2.5), q_rint_f32(-2.5)), (3, -3));
        assert!(q_equal_f32(1.0009, 1.0) && !q_equal_f32(1.002, 1.0));
        assert!(q_equal_1_f64(0.9995) && !q_equal_1_f64(0.998));
    }
}
