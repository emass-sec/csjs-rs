// SPDX-License-Identifier: GPL-3.0-or-later
//! Native implementations: glibc (the process's libm.so.6), Arm upstream (C, built by build.rs
//! with its public names renamed to `aor_*`), the `libm` crate, the Rust port, and the
//! double-precision glibc result rounded to f32 (a tiebreaker only, not a candidate).

extern "C" {
    fn sinf(x: f32) -> f32;
    fn cosf(x: f32) -> f32;
    fn sincosf(x: f32, s: *mut f32, c: *mut f32);
    fn acosf(x: f32) -> f32;
    fn atan2f(y: f32, x: f32) -> f32;
    fn powf(x: f32, y: f32) -> f32;
    fn aor_sinf(x: f32) -> f32;
    fn aor_cosf(x: f32) -> f32;
    fn aor_sincosf(x: f32, s: *mut f32, c: *mut f32);
    fn aor_acosf(x: f32) -> f32;
    fn aor_atan2f(y: f32, x: f32) -> f32;
    fn aor_powf(x: f32, y: f32) -> f32;
}

/// One-argument functions, by name; `sincosf.sin`/`.cos` are the two outputs of one call.
pub const FUNCS1: [&str; 5] = ["sinf", "cosf", "sincosf.sin", "sincosf.cos", "acosf"];
pub const IMPLS1: [&str; 5] = ["aor", "glibc", "rlibm", "port", "dbl"];

/// Some(output) if `imp` provides `func`.
#[inline(always)]
pub fn eval1(func: usize, imp: usize, x: f32) -> Option<f32> {
    unsafe {
        let sc = |f: unsafe extern "C" fn(f32, *mut f32, *mut f32), x: f32| {
            let (mut s, mut c) = (0f32, 0f32);
            f(x, &mut s, &mut c);
            (s, c)
        };
        Some(match (func, imp) {
            (0, 0) => aor_sinf(x),
            (1, 0) => aor_cosf(x),
            (2, 0) => sc(aor_sincosf, x).0,
            (3, 0) => sc(aor_sincosf, x).1,
            (4, 0) => aor_acosf(x),
            (0, 1) => sinf(x),
            (1, 1) => cosf(x),
            (2, 1) => sc(sincosf, x).0,
            (3, 1) => sc(sincosf, x).1,
            (4, 1) => acosf(x),
            (0, 2) => libm::sinf(x),
            (1, 2) => libm::cosf(x),
            (2, 2) => libm::sincosf(x).0,
            (3, 2) => libm::sincosf(x).1,
            (4, 2) => libm::acosf(x),
            (0, 3) => crate::port::sinf(x),
            (1, 3) => crate::port::cosf(x),
            (2, 3) => crate::port::sincosf(x).0,
            (3, 3) => crate::port::sincosf(x).1,
            (0 | 2, 4) => (x as f64).sin() as f32,
            (1 | 3, 4) => (x as f64).cos() as f32,
            (4, 4) => (x as f64).acos() as f32,
            _ => return None,
        })
    }
}

pub const FUNCS2: [&str; 2] = ["atan2f", "powf"];
pub const IMPLS2: [&str; 4] = ["aor", "glibc", "rlibm", "dbl"];

#[inline(always)]
pub fn eval2(func: usize, imp: usize, a: f32, b: f32) -> f32 {
    unsafe {
        match (func, imp) {
            (0, 0) => aor_atan2f(a, b),
            (1, 0) => aor_powf(a, b),
            (0, 1) => atan2f(a, b),
            (1, 1) => powf(a, b),
            (0, 2) => libm::atan2f(a, b),
            (1, 2) => libm::powf(a, b),
            (0, _) => (a as f64).atan2(b as f64) as f32,
            _ => (a as f64).powf(b as f64) as f32,
        }
    }
}
