// SPDX-License-Identifier: GPL-3.0-or-later
//! The vector helpers of ReGameDLL's `pm_shared/pm_math.cpp` and `common/mathlib.h`, as compiled
//! for the reference server (`real_t` is `float`: `PLAY_GAMEDLL` is not defined).
//!
//! Rule for the whole crate: every C expression is evaluated with the C++ types. `float op float`
//! is `f32`; anything with a `double` literal or variable is promoted to `f64` and rounded once on
//! assignment. Operations keep C's left-to-right grouping. No fused multiply-add, no platform math:
//! sine and cosine come from `csrs-math` (glibc's algorithm), square roots are IEEE `sqrt`.

use crate::abi::Vec3;

pub const ORIGIN: Vec3 = [0.0; 3];

#[inline]
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `VectorScale(in, scale, out)`: `scale * in[i]`.
#[inline]
pub fn scale(v: Vec3, s: f32) -> Vec3 {
    [s * v[0], s * v[1], s * v[2]]
}

/// `VectorMA(a, scale, b, out)`: `a[i] + scale * b[i]`.
#[inline]
pub fn ma(a: Vec3, s: f32, b: Vec3) -> Vec3 {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}

#[inline]
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `Length`: a `float` sum started at `0.0f`, then `sqrt`.
#[inline]
pub fn length(v: Vec3) -> f32 {
    let mut l = 0.0f32;
    for x in v {
        l += x * x;
    }
    l.sqrt()
}

/// `VectorNormalize`: returns the length; scales by `float(1.0 / length)` when it is non-zero
/// (a NaN length counts as non-zero, as in C).
#[inline]
pub fn normalize(v: &mut Vec3) -> f32 {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length != 0.0 {
        let ilength = (1.0 / length as f64) as f32;
        v[0] *= ilength;
        v[1] *= ilength;
        v[2] *= ilength;
    }
    length
}

/// `VectorCompare`.
#[inline]
pub fn equal(a: Vec3, b: Vec3) -> bool {
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}

/// `IS_NAN`: the exponent bits all set, so it is true for infinities too.
#[inline]
pub fn is_nan(x: f32) -> bool {
    const NANMASK: u32 = 255 << 23;
    x.to_bits() & NANMASK == NANMASK
}

/// Degrees to radians as `AngleVectors` converts: `real_t(angle * (M_PI * 2 / 360))`.
#[inline]
fn rad(a: f32) -> f32 {
    (a as f64 * (core::f64::consts::PI * 2.0 / 360.0)) as f32
}

/// `AngleVectors(angles, forward, right, up)`: GCC merges each `sin`/`cos` pair into one `sincosf`.
pub fn angle_vectors(angles: Vec3) -> (Vec3, Vec3, Vec3) {
    const PITCH: usize = 0;
    const YAW: usize = 1;
    const ROLL: usize = 2;
    let (sy, cy) = csrs_math::sincosf(rad(angles[YAW]));
    let (sp, cp) = csrs_math::sincosf(rad(angles[PITCH]));
    let (sr, cr) = csrs_math::sincosf(rad(angles[ROLL]));
    let forward = [cp * cy, cp * sy, -sp];
    // `-1 * sr * ...` as in `AngleVectors`; the same as `-sr * ...` except for the sign of a NaN.
    #[allow(clippy::neg_multiply)]
    let right = [-1.0 * sr * sp * cy + -1.0 * cr * -sy, -1.0 * sr * sp * sy + -1.0 * cr * cy, -1.0 * sr * cp];
    let up = [cr * sp * cy + -sr * -sy, cr * sp * sy + -sr * cy, cr * cp];
    (forward, right, up)
}

/// The template `min` and `max` of `common/mathlib.h` (`Q_min`, `Q_max` in this build).
#[inline]
pub fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

#[inline]
pub fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}
