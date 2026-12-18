// SPDX-License-Identifier: GPL-3.0-or-later
//! LD_PRELOAD shim for pm-replay (i686): interposes the libm functions the game library imports
//! (`sincosf`, `sinf`, `cosf`, `acosf`, `atan2f`, `powf`).
//! - `CSRS_MATH=glibc|aor|port|rlibm` picks the implementation (default glibc: the process's
//!   `libm.so.6`, opened by name, because pm-replay loads the game library and its libm with
//!   RTLD_LOCAL, out of RTLD_NEXT's reach); `port` covers sine and cosine only, glibc the rest.
//! - `CSRS_MATH_LOG=<file>` appends one record per call: tag, arg a, arg b, out 1, out 2 (u32 LE;
//!   tags 1 sinf, 2 cosf, 3 sincosf, 4 acosf, 5 atan2f (a = y, b = x), 6 powf), and prints call
//!   counts per function to stderr at exit.
use core::ffi::{c_char, c_int, c_void};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

extern "C" {
    fn dlsym(h: *mut c_void, s: *const c_char) -> *mut c_void;
    fn dlopen(f: *const c_char, mode: c_int) -> *mut c_void;
    fn atexit(f: extern "C" fn()) -> c_int;
    fn aor_sinf(x: f32) -> f32;
    fn aor_cosf(x: f32) -> f32;
    fn aor_sincosf(x: f32, s: *mut f32, c: *mut f32);
    fn aor_acosf(x: f32) -> f32;
    fn aor_atan2f(y: f32, x: f32) -> f32;
    fn aor_powf(x: f32, y: f32) -> f32;
}
const RTLD_NOW: c_int = 2;

#[derive(Clone, Copy, PartialEq)]
enum Imp {
    Glibc,
    Aor,
    Port,
    Rlibm,
}

struct Next {
    sinf: extern "C" fn(f32) -> f32,
    cosf: extern "C" fn(f32) -> f32,
    sincosf: extern "C" fn(f32, *mut f32, *mut f32),
    acosf: extern "C" fn(f32) -> f32,
    atan2f: extern "C" fn(f32, f32) -> f32,
    powf: extern "C" fn(f32, f32) -> f32,
}

struct State {
    imp: Imp,
    next: Next,
    log: Option<Mutex<std::io::BufWriter<std::fs::File>>>,
}

static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
static STATE: OnceLock<State> = OnceLock::new();

extern "C" fn at_exit() {
    if let Some(l) = STATE.get().and_then(|s| s.log.as_ref()) {
        let _ = l.lock().unwrap().flush();
    }
    let n: Vec<u64> = COUNTS.iter().map(|c| c.load(Ordering::Relaxed)).collect();
    eprintln!("math-parity-shim: calls sinf {} cosf {} sincosf {} acosf {} atan2f {} powf {}", n[1], n[2], n[3], n[4], n[5], n[6]);
}

fn state() -> &'static State {
    STATE.get_or_init(|| unsafe {
        let libm = dlopen(c"libm.so.6".as_ptr(), RTLD_NOW);
        assert!(!libm.is_null(), "dlopen libm.so.6");
        let s = |n: &core::ffi::CStr| {
            let p = dlsym(libm, n.as_ptr());
            assert!(!p.is_null(), "dlsym(libm, {n:?})");
            p
        };
        let next = Next {
            sinf: core::mem::transmute(s(c"sinf")),
            cosf: core::mem::transmute(s(c"cosf")),
            sincosf: core::mem::transmute(s(c"sincosf")),
            acosf: core::mem::transmute(s(c"acosf")),
            atan2f: core::mem::transmute(s(c"atan2f")),
            powf: core::mem::transmute(s(c"powf")),
        };
        let imp = match std::env::var("CSRS_MATH").as_deref() {
            Ok("aor") => Imp::Aor,
            Ok("port") => Imp::Port,
            Ok("rlibm") => Imp::Rlibm,
            Ok("glibc") | Err(_) => Imp::Glibc,
            Ok(o) => panic!("CSRS_MATH={o}: glibc, aor, port or rlibm"),
        };
        let log = std::env::var("CSRS_MATH_LOG").ok().map(|p| {
            let f = std::fs::OpenOptions::new().create(true).append(true).open(p).expect("CSRS_MATH_LOG");
            Mutex::new(std::io::BufWriter::with_capacity(1 << 20, f))
        });
        atexit(at_exit);
        eprintln!("math-parity-shim: CSRS_MATH={}", ["glibc", "aor", "port", "rlibm"][imp as usize]);
        State { imp, next, log }
    })
}

fn rec(st: &State, tag: u32, a: f32, b: f32, o1: f32, o2: f32) {
    COUNTS[tag as usize].fetch_add(1, Ordering::Relaxed);
    if let Some(l) = &st.log {
        let mut w = l.lock().unwrap();
        for v in [tag, a.to_bits(), b.to_bits(), o1.to_bits(), o2.to_bits()] {
            let _ = w.write_all(&v.to_le_bytes());
        }
    }
}

#[no_mangle]
pub extern "C" fn sinf(x: f32) -> f32 {
    let st = state();
    let o = match st.imp {
        Imp::Glibc => (st.next.sinf)(x),
        Imp::Aor => unsafe { aor_sinf(x) },
        Imp::Port => math_parity::port::sinf(x),
        Imp::Rlibm => libm::sinf(x),
    };
    rec(st, 1, x, 0.0, o, 0.0);
    o
}

#[no_mangle]
pub extern "C" fn cosf(x: f32) -> f32 {
    let st = state();
    let o = match st.imp {
        Imp::Glibc => (st.next.cosf)(x),
        Imp::Aor => unsafe { aor_cosf(x) },
        Imp::Port => math_parity::port::cosf(x),
        Imp::Rlibm => libm::cosf(x),
    };
    rec(st, 2, x, 0.0, o, 0.0);
    o
}

/// # Safety
/// `s` and `c` must be valid for writes, as for the C function.
#[no_mangle]
pub unsafe extern "C" fn sincosf(x: f32, s: *mut f32, c: *mut f32) {
    let st = state();
    let (a, b) = match st.imp {
        Imp::Glibc => {
            let (mut a, mut b) = (0f32, 0f32);
            (st.next.sincosf)(x, &mut a, &mut b);
            (a, b)
        }
        Imp::Aor => {
            let (mut a, mut b) = (0f32, 0f32);
            aor_sincosf(x, &mut a, &mut b);
            (a, b)
        }
        Imp::Port => math_parity::port::sincosf(x),
        Imp::Rlibm => libm::sincosf(x),
    };
    *s = a;
    *c = b;
    rec(st, 3, x, 0.0, a, b);
}

#[no_mangle]
pub extern "C" fn acosf(x: f32) -> f32 {
    let st = state();
    let o = match st.imp {
        Imp::Glibc | Imp::Port => (st.next.acosf)(x),
        Imp::Aor => unsafe { aor_acosf(x) },
        Imp::Rlibm => libm::acosf(x),
    };
    rec(st, 4, x, 0.0, o, 0.0);
    o
}

#[no_mangle]
pub extern "C" fn atan2f(y: f32, x: f32) -> f32 {
    let st = state();
    let o = match st.imp {
        Imp::Glibc | Imp::Port => (st.next.atan2f)(y, x),
        Imp::Aor => unsafe { aor_atan2f(y, x) },
        Imp::Rlibm => libm::atan2f(y, x),
    };
    rec(st, 5, y, x, o, 0.0);
    o
}

#[no_mangle]
pub extern "C" fn powf(x: f32, y: f32) -> f32 {
    let st = state();
    let o = match st.imp {
        Imp::Glibc | Imp::Port => (st.next.powf)(x, y),
        Imp::Aor => unsafe { aor_powf(x, y) },
        Imp::Rlibm => libm::powf(x, y),
    };
    rec(st, 6, x, y, o, 0.0);
    o
}
