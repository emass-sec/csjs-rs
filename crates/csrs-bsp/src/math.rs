// SPDX-License-Identifier: GPL-3.0-or-later
//! The vector helpers of `public/xash3d_mathlib.h`, in the operation order of the C macros, in single
//! precision. The reference build is SSE2 with `-ffp-contract=off` (no fused multiply-add), and the header
//! includes `<tgmath.h>`, so `sqrt` and `fabs` of a `float` are the single-precision functions.

pub type Vec3 = [f32; 3];

/// `DotProduct` (`:96`): `x0*y0 + x1*y1 + x2*y2`, left to right.
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `DotProductPrecise` (`:98`): the same in double.
pub fn dot_precise(a: Vec3, b: [f32; 4]) -> f64 {
    f64::from(a[0]) * f64::from(b[0]) + f64::from(a[1]) * f64::from(b[1]) + f64::from(a[2]) * f64::from(b[2])
}

/// `CrossProduct` (`:99`).
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `VectorNormalize` (`:131`): the length in single precision, its reciprocal if not zero, then each
/// component multiplied by it (so a zero vector stays zero).
pub fn normalize(v: Vec3) -> Vec3 {
    let mut ilength = dot(v, v).sqrt();
    if ilength != 0.0 {
        ilength = 1.0 / ilength;
    }
    scale(v, ilength)
}

/// `VectorAverage` (`:121`).
pub fn average(a: Vec3, b: Vec3) -> Vec3 {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5]
}

/// `ClearBounds` (`:403-408`).
pub const CLEAR_MINS: Vec3 = [999_999.0; 3];
pub const CLEAR_MAXS: Vec3 = [-999_999.0; 3];

/// `AddPointToBounds` (`:443-452`): strict comparisons, so NaN never enters.
pub fn add_point_to_bounds(v: Vec3, mins: &mut Vec3, maxs: &mut Vec3) {
    for i in 0..3 {
        if v[i] < mins[i] {
            mins[i] = v[i];
        }
        if v[i] > maxs[i] {
            maxs[i] = v[i];
        }
    }
}

/// `Q_max` (`:85`): `a > b ? a : b`.
pub fn q_max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// `Q_min` (`:82`): `a < b ? a : b`.
pub fn q_min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// `RadiusFromBounds` (`:428-441`).
pub fn radius_from_bounds(mins: Vec3, maxs: Vec3) -> f32 {
    let mut corner = [0.0; 3];
    for i in 0..3 {
        corner[i] = q_max(mins[i].abs(), maxs[i].abs());
    }
    dot(corner, corner).sqrt()
}

/// `PlaneTypeForNormal` (`:474-483`): 0, 1, 2 for a normal exactly on an axis, else 3.
pub fn plane_type_for_normal(n: Vec3) -> u8 {
    if n[0] == 1.0 {
        0
    } else if n[1] == 1.0 {
        1
    } else if n[2] == 1.0 {
        2
    } else {
        3
    }
}

/// A C conversion from `float` to `int` as the SSE2 build performs it (`cvttss2si`): truncation, and
/// `INT_MIN` for NaN or a value out of range (undefined in C, this value on x86).
pub fn f2i(x: f32) -> i32 {
    if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 {
        i32::MIN
    } else {
        x as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_follow_the_macros() {
        assert_eq!(normalize([0.0, 0.0, 0.0]), [0.0; 3]);
        assert_eq!(normalize([3.0, 0.0, 4.0]), [0.6, 0.0, 0.8]);
        assert_eq!(plane_type_for_normal([0.0, 1.0, 0.0]), 1);
        assert_eq!(plane_type_for_normal([0.0, -1.0, 0.0]), 3);
        assert_eq!(radius_from_bounds([-3.0, 0.0, -1.0], [1.0, 4.0, 0.0]), 5.0990195);
        assert_eq!(f2i(-1.5), -1);
        assert_eq!(f2i(f32::NAN), i32::MIN);
        assert_eq!(f2i(3e9), i32::MIN);
        // q_max keeps the second argument when the comparison is false, NaN included.
        assert_eq!(q_max(f32::NAN, 1.0), 1.0);
        assert!(q_max(1.0, f32::NAN).is_nan());
        let (mut lo, mut hi) = (CLEAR_MINS, CLEAR_MAXS);
        add_point_to_bounds([1.0, f32::NAN, -2.0], &mut lo, &mut hi);
        assert_eq!((lo[0], lo[1], hi[2]), (1.0, 999_999.0, -2.0));
    }
}
