// SPDX-License-Identifier: GPL-3.0-or-later
//! The vector and matrix helpers the world code calls, in the C operation order, single precision (the SSE2
//! reference build: `-mfpmath=sse -ffp-contract=off`, so no fused multiply-add and no excess precision).
//! `public/xash3d_mathlib.h` (macros) and `public/matrixlib.c` (the 4x4 matrix functions). Both include
//! `<tgmath.h>`, so `sin`, `cos` and `sqrt` of a `float` are the single-precision functions; `sinf` and `cosf`
//! come from `csrs-math`, which gives glibc 2.36's bits.

pub use csrs_bsp::math::{add, dot, scale, sub, Vec3};
use csrs_bsp::Plane;

/// `VectorLerp` (`xash3d_mathlib.h:130`): `v1 + lerp * (v2 - v1)`, per component.
pub fn lerp(v1: Vec3, f: f32, v2: Vec3) -> Vec3 {
    [v1[0] + f * (v2[0] - v1[0]), v1[1] + f * (v2[1] - v1[1]), v1[2] + f * (v2[2] - v1[2])]
}

/// `VectorIsNull` (`:140`): every component equals zero (so -0.0 counts as zero, NaN does not).
pub fn is_null(v: Vec3) -> bool {
    v[0] == 0.0 && v[1] == 0.0 && v[2] == 0.0
}

pub fn neg(v: Vec3) -> Vec3 {
    [-v[0], -v[1], -v[2]]
}

/// `PlaneDiff` (`:143`): the axial shortcut for `type < 3`, else the dot product, minus the distance.
pub fn plane_diff(p: Vec3, plane: &Plane) -> f32 {
    let d = if plane.kind < 3 { p[plane.kind as usize] } else { dot(p, plane.normal) };
    d - plane.dist
}

/// `BoundsIntersect` (`xash3d_mathlib.h`): no axis separates the boxes (comparisons are strict, so touching
/// boxes intersect).
pub fn bounds_intersect(mins1: Vec3, maxs1: Vec3, mins2: Vec3, maxs2: Vec3) -> bool {
    !(mins1[0] > maxs2[0]
        || mins1[1] > maxs2[1]
        || mins1[2] > maxs2[2]
        || maxs1[0] < mins2[0]
        || maxs1[1] < mins2[1]
        || maxs1[2] < mins2[2])
}

/// `matrix4x4`: rows of four floats.
pub type Matrix4 = [[f32; 4]; 4];

/// The angle in radians as `Matrix4x4_CreateFromEntity` computes it: `angles[i] * (M_PI2 / 360.0f)` is a double
/// product (the constant is a double), stored into a `float`.
fn rad(deg: f32) -> f32 {
    const K: f64 = core::f64::consts::PI * 2.0 / 360.0;
    (f64::from(deg) * K) as f32
}

/// `Matrix4x4_CreateFromEntity` (`matrixlib.c:278-376`): three branches by which angles are non-zero (roll, then
/// pitch, then yaw), each with its own operation order.
pub fn matrix_from_entity(angles: Vec3, origin: Vec3, scale: f32) -> Matrix4 {
    const PITCH: usize = 0;
    const YAW: usize = 1;
    const ROLL: usize = 2;
    let mut m = [[0.0f32; 4]; 4];
    m[3][3] = 1.0;
    if angles[ROLL] != 0.0 {
        let (sy, cy) = csrs_math::sincosf(rad(angles[YAW]));
        let (sp, cp) = csrs_math::sincosf(rad(angles[PITCH]));
        let (sr, cr) = csrs_math::sincosf(rad(angles[ROLL]));
        m[0] = [(cp * cy) * scale, (sr * sp * cy + cr * -sy) * scale, (cr * sp * cy + -sr * -sy) * scale, origin[0]];
        m[1] = [(cp * sy) * scale, (sr * sp * sy + cr * cy) * scale, (cr * sp * sy + -sr * cy) * scale, origin[1]];
        m[2] = [(-sp) * scale, (sr * cp) * scale, (cr * cp) * scale, origin[2]];
    } else if angles[PITCH] != 0.0 {
        let (sy, cy) = csrs_math::sincosf(rad(angles[YAW]));
        let (sp, cp) = csrs_math::sincosf(rad(angles[PITCH]));
        m[0] = [(cp * cy) * scale, (-sy) * scale, (sp * cy) * scale, origin[0]];
        m[1] = [(cp * sy) * scale, cy * scale, (sp * sy) * scale, origin[1]];
        m[2] = [(-sp) * scale, 0.0, cp * scale, origin[2]];
    } else if angles[YAW] != 0.0 {
        let (sy, cy) = csrs_math::sincosf(rad(angles[YAW]));
        m[0] = [cy * scale, (-sy) * scale, 0.0, origin[0]];
        m[1] = [sy * scale, cy * scale, 0.0, origin[1]];
        m[2] = [0.0, 0.0, scale, origin[2]];
    } else {
        m[0] = [scale, 0.0, 0.0, origin[0]];
        m[1] = [0.0, scale, 0.0, origin[1]];
        m[2] = [0.0, 0.0, scale, origin[2]];
    }
    m
}

/// `Matrix4x4_VectorITransform` (`matrixlib.c:236-245`): subtract the translation, then the transposed rotation.
pub fn matrix_itransform(m: &Matrix4, v: Vec3) -> Vec3 {
    let dir = [v[0] - m[0][3], v[1] - m[1][3], v[2] - m[2][3]];
    [
        dir[0] * m[0][0] + dir[1] * m[1][0] + dir[2] * m[2][0],
        dir[0] * m[0][1] + dir[1] * m[1][1] + dir[2] * m[2][1],
        dir[0] * m[0][2] + dir[1] * m[1][2] + dir[2] * m[2][2],
    ]
}

/// `Matrix4x4_VectorTransform` (`matrixlib.c:229-234`).
pub fn matrix_transform(m: &Matrix4, v: Vec3) -> Vec3 {
    [
        v[0] * m[0][0] + v[1] * m[0][1] + v[2] * m[0][2] + m[0][3],
        v[0] * m[1][0] + v[1] * m[1][1] + v[2] * m[1][2] + m[1][3],
        v[0] * m[2][0] + v[1] * m[2][1] + v[2] * m[2][2] + m[2][3],
    ]
}

/// `Matrix4x4_TransformPositivePlane` (`matrixlib.c:402-411`): the normal rotated and divided by the first row's
/// length (`sqrtf`), the distance scaled and moved by the translation.
pub fn matrix_transform_positive_plane(m: &Matrix4, normal: Vec3, d: f32) -> (Vec3, f32) {
    let scale = (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]).sqrt();
    let iscale = 1.0 / scale;
    let out = [
        (normal[0] * m[0][0] + normal[1] * m[0][1] + normal[2] * m[0][2]) * iscale,
        (normal[0] * m[1][0] + normal[1] * m[1][1] + normal[2] * m[1][2]) * iscale,
        (normal[0] * m[2][0] + normal[1] * m[2][1] + normal[2] * m[2][2]) * iscale,
    ];
    let dist = d * scale + (out[0] * m[0][3] + out[1] * m[1][3] + out[2] * m[2][3]);
    (out, dist)
}

/// `Matrix4x4_Invert_Simple` (`matrixlib.c:413-441`): transpose times the squared reciprocal scale of row 0.
/// `Matrix4x4_ConcatTransforms` (`public/matrixlib.c:262-276`): `in1 * in2` for affine 3x4 matrices.
pub fn matrix_concat(in1: &Matrix4, in2: &Matrix4) -> Matrix4 {
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = in1[r][0] * in2[0][c] + in1[r][1] * in2[1][c] + in1[r][2] * in2[2][c];
        }
        out[r][3] = in1[r][0] * in2[0][3] + in1[r][1] * in2[1][3] + in1[r][2] * in2[2][3] + in1[r][3];
    }
    out[3] = [0.0, 0.0, 0.0, 1.0];
    out
}

/// `Matrix4x4_ConvertToEntity` (`public/matrixlib.c:379-400`): angles in degrees and the origin. `matrixlib.c`
/// includes `xash3d_mathlib.h`, which includes `<tgmath.h>` (`:21`): `sqrt` and `atan2` of floats are `sqrtf` and
/// `atan2f` (S4 task 9); `RAD2DEG` is in double, then the angles are stored as floats. `csrs_math::atan2f` gives glibc
/// i386's `atan2f` on every target (S4-R R7).
pub fn matrix_to_entity(m: &Matrix4) -> (Vec3, Vec3) {
    use csrs_math::atan2f;
    let xy = (m[0][0] * m[0][0] + m[1][0] * m[1][0]).sqrt();
    let deg = |r: f32| (f64::from(r) * (180.0 / std::f64::consts::PI)) as f32;
    let angles = if xy > 0.001 {
        [deg(atan2f(-m[2][0], xy)), deg(atan2f(m[1][0], m[0][0])), deg(atan2f(m[2][1], m[2][2]))]
    } else {
        [deg(atan2f(-m[2][0], xy)), deg(atan2f(-m[0][1], m[1][1])), 0.0]
    };
    (angles, [m[0][3], m[1][3], m[2][3]])
}

pub fn matrix_invert_simple(m: &Matrix4) -> Matrix4 {
    let scale = 1.0 / (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]);
    let mut o = [[0.0f32; 4]; 4];
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = m[j][i] * scale;
        }
    }
    for row in o.iter_mut().take(3) {
        row[3] = -(m[0][3] * row[0] + m[1][3] * row[1] + m[2][3] * row[2]);
    }
    o[3] = [0.0, 0.0, 0.0, 1.0];
    o
}

/// `World_TransformAABB` (`engine/common/world.c:28-67`): the eight corners through the inverse's rows (a
/// `DotProduct` with each row's first three floats), then an empty box if any axis came out inverted.
pub fn transform_aabb(m: &Matrix4, mins: Vec3, maxs: Vec3) -> (Vec3, Vec3) {
    let it = matrix_invert_simple(m);
    let (mut lo, mut hi) = (csrs_bsp::math::CLEAR_MINS, csrs_bsp::math::CLEAR_MAXS);
    for i in 0..8 {
        let p1 = [
            if i & 1 != 0 { mins[0] } else { maxs[0] },
            if i & 2 != 0 { mins[1] } else { maxs[1] },
            if i & 4 != 0 { mins[2] } else { maxs[2] },
        ];
        let row = |r: usize| [it[r][0], it[r][1], it[r][2]];
        let p2 = [dot(p1, row(0)), dot(p1, row(1)), dot(p1, row(2))];
        for k in 0..3 {
            if p2[k] < lo[k] {
                lo[k] = p2[k];
            }
            if p2[k] > hi[k] {
                hi[k] = p2[k];
            }
        }
    }
    if (0..3).any(|k| lo[k] > hi[k]) {
        return ([0.0; 3], [0.0; 3]);
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_and_null_follow_the_macros() {
        assert_eq!(lerp([0.0, 10.0, -4.0], 0.25, [8.0, 30.0, 4.0]), [2.0, 15.0, -2.0]);
        assert!(is_null([-0.0, 0.0, 0.0]));
        assert!(!is_null([f32::NAN, 0.0, 0.0]));
        let p = Plane { normal: [0.0, 0.0, 1.0], dist: 2.0, kind: 2, signbits: 0 };
        assert_eq!(plane_diff([5.0, 6.0, 7.0], &p), 5.0);
        // A non-axial plane takes the dot product even when the normal is axial.
        let q = Plane { normal: [0.0, 1.0, 0.0], dist: 1.0, kind: 3, signbits: 0 };
        assert_eq!(plane_diff([5.0, 6.0, 7.0], &q), 5.0);
        assert!(bounds_intersect([0.0; 3], [1.0; 3], [1.0; 3], [2.0; 3]));
        assert!(!bounds_intersect([0.0; 3], [1.0; 3], [1.5, 0.0, 0.0], [2.0; 3]));
    }

    #[test]
    fn matrices_round_trip() {
        let m = matrix_from_entity([0.0, 90.0, 0.0], [10.0, 20.0, 30.0], 1.0);
        let p = matrix_itransform(&m, [10.0, 21.0, 30.0]);
        // Yaw 90 maps +x to +y, so the world point one unit along +y is one unit along local +x.
        assert!((p[0] - 1.0).abs() < 1e-6 && p[1].abs() < 1e-6 && p[2] == 0.0, "{p:?}");
        let back = matrix_transform(&m, p);
        assert!((back[1] - 21.0).abs() < 1e-5);
        let identity = matrix_from_entity([0.0; 3], [1.0, 2.0, 3.0], 1.0);
        assert_eq!(matrix_itransform(&identity, [1.0, 2.0, 3.0]), [0.0; 3]);
        let (n, d) = matrix_transform_positive_plane(&identity, [0.0, 0.0, 1.0], 5.0);
        assert_eq!((n, d), ([0.0, 0.0, 1.0], 8.0));
        let (lo, hi) = transform_aabb(&m, [-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
        assert!((lo[0] + 2.0).abs() < 1e-6 && (hi[1] - 1.0).abs() < 1e-6 && lo[2] == -3.0, "{lo:?} {hi:?}");
    }
}
