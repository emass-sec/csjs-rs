// SPDX-License-Identifier: GPL-3.0-or-later
//! pm-replay: runs a game library's movement code against a format v2 recording.
//!
//! The library (`cs_server.so`, any reference build) is loaded into this process on its own: no
//! engine, no map. Each recorded `PM_Init` and `PM_Move` call is run in stream order, starting from
//! the recorded state and entities. Every callback is answered from the recording, after its
//! arguments are checked against the recorded ones, so all builds see identical inputs, initial
//! states and world-query answers; any difference is the library's own arithmetic or logic.
//! Comparison and diagnostics: `src/compare.rs`; design: `docs/float-determinism.md`.
//!
//! Usage (i686 Linux, normally through scripts/pm-replay.sh):
//!   pm-replay --lib <cs_server.so> --stream <pmove-v2.bin> [--report <file.md>] [--tsv <file.tsv>]
//!             [--keep <n logic calls to list>] [--max-calls <n>] [--name <stream name for the report>]
//! Exit status: 0 when every call is exact (strict pass), 1 when any call differs, 2 on errors.
//!
//! Built for `wasm32-unknown-emscripten` (experiments/client-parity), the library is linked in
//! statically instead of loaded: it must define `GiveFnptrsToDll`, `GetEntityAPI` and
//! `rgStuckLast`, and `--lib` names the file only for the report's hash. The library is the
//! client's C movement code, or with feature `rust-pmove` the Rust port (`csrs-pmove-dll`).

// With feature `rust-pmove` the Rust movement library provides the statically linked symbols.
#[cfg(feature = "rust-pmove")]
use csrs_pmove_dll as _;

#[cfg(not(any(all(target_arch = "x86", target_os = "linux"), target_os = "emscripten")))]
fn main() {
    eprintln!("pm-replay loads a 32-bit game library: build it for i686-unknown-linux-gnu (scripts/pm-replay.sh)");
    std::process::exit(2);
}

#[cfg(any(all(target_arch = "x86", target_os = "linux"), target_os = "emscripten"))]
fn main() {
    std::process::exit(imp::main());
}

#[cfg(any(all(target_arch = "x86", target_os = "linux"), target_os = "emscripten"))]
mod imp {
    use core::ffi::{c_char, c_int, c_void, CStr};
    use std::collections::BTreeMap;
    use std::ffi::CString;
    use std::fmt::Write as _;
    use std::sync::atomic::{AtomicU32, Ordering};

    use csrs_spy::compare::{self, CallClass, CallReport, Stats};
    use csrs_spy::pmq::{self, layout as L, Enc, Fn, Query};
    use csrs_spy::record::pm;
    use csrs_spy::stream::{self, Ent, Event, RecCall};
    use csrs_spy::{fpenv, names};

    #[cfg(target_os = "linux")]
    extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }
    #[cfg(target_os = "linux")]
    const RTLD_NOW: c_int = 2;
    #[cfg(target_os = "linux")]
    const RTLD_LOCAL: c_int = 0;
    // The statically linked library (experiments/client-parity/adapter.cpp and the client's
    // movement code).
    #[cfg(target_os = "emscripten")]
    extern "C" {
        fn GiveFnptrsToDll(funcs: *const usize, globals: *mut u8);
        fn GetEntityAPI(table: *mut usize, version: c_int) -> c_int;
        static mut rgStuckLast: [u8; 256];
    }

    // ---- the engine side: everything the library may call outside the playermove callbacks ----

    /// Calls per engine-table slot. Only `pfnPEntityOfEntIndex` is expected during movement.
    static TRAPS: [AtomicU32; 159] = [const { AtomicU32::new(0) }; 159];

    unsafe extern "C" fn trap<const N: usize>() -> usize {
        TRAPS[N].fetch_add(1, Ordering::Relaxed);
        0
    }
    macro_rules! traps { ($($n:literal)*) => { [$(trap::<$n> as *const () as usize),*] } }

    const EDICT_STRIDE: usize = 1024; // more than sizeof(edict_t); only two fields are read
    const EDICT_PRIVATE: usize = 124; // offsetof(edict_t, pvPrivateData), layout/head-fields.c
    const GLOBALS_MAXCLIENTS: usize = 144; // offsetof(globalvars_t, maxClients), same check
    const BLOB: usize = 1 << 16;
    static mut EDICTS: *mut u8 = core::ptr::null_mut();
    static ENT_LOOKUPS: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn ent_of_index(i: c_int) -> *mut u8 {
        ENT_LOOKUPS.fetch_add(1, Ordering::Relaxed);
        if (0..=32).contains(&i) { EDICTS.add(i as usize * EDICT_STRIDE) } else { core::ptr::null_mut() }
    }

    /// Fake player objects. `UTIL_PlayerByIndex` reads `edict->pvPrivateData`; `CSPlayer()` reads one
    /// pointer field of that object (`m_pEntity`). Every word of the fake object holds the address of
    /// a zeroed `CCSPlayer` stand-in, so the field's offset does not matter. Zero is the constructor's
    /// value for every field the movement code reads (`public/regamedll/API/CSPlayer.h:43-60`;
    /// `m_MovementVersion` 0.0.0), which the x87 self-replay confirms.
    unsafe fn make_world() -> (Vec<usize>, Vec<u8>) {
        let csplayer = Box::leak(vec![0u8; BLOB].into_boxed_slice()).as_mut_ptr();
        let object = Box::leak(vec![0u8; BLOB].into_boxed_slice()).as_mut_ptr();
        for w in 0..BLOB / 4 {
            core::ptr::write_unaligned(object.add(w * 4) as *mut usize, csplayer as usize);
        }
        let edicts = Box::leak(vec![0u8; EDICT_STRIDE * 33].into_boxed_slice()).as_mut_ptr();
        for i in 1..=32 {
            core::ptr::write_unaligned(edicts.add(i * EDICT_STRIDE + EDICT_PRIVATE) as *mut usize, object as usize);
        }
        EDICTS = edicts;
        let mut table: Vec<usize> = traps!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103 104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119 120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135 136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151 152 153 154 155 156 157 158).to_vec();
        let slot = names::ENGINE_FUNCS.iter().position(|n| *n == "pfnPEntityOfEntIndex").expect("slot");
        table[slot] = ent_of_index as *const () as usize;
        let mut globals = vec![0u8; 4096];
        globals[GLOBALS_MAXCLIENTS..GLOBALS_MAXCLIENTS + 4].copy_from_slice(&32i32.to_le_bytes());
        (table, globals)
    }

    // ---- per-call replay state ----

    struct Ctx {
        expected: Vec<Query>,
        cursor: usize,
        derailed: bool,
        report: CallReport,
        pm: *mut u8,
        ents: [Vec<Ent>; 3],
        /// (our hull buffer, recorded raw pointer, handle)
        hulls: Vec<(Box<[u8; 40]>, u32, i32)>,
        /// (our file buffer, recorded raw pointer)
        files: Vec<(Box<[u8]>, u32)>,
        strings: Vec<CString>,
        trace_buf: Box<[u8; 68]>,
    }
    static mut CTX: Option<Ctx> = None;

    #[allow(static_mut_refs)]
    unsafe fn ctx() -> &'static mut Ctx {
        CTX.as_mut().expect("callback outside a replayed call")
    }

    fn fn_name(id: u16) -> &'static str {
        pmq::fn_info(id).map_or("?", |f| f.1)
    }

    /// The next recorded query, if it is a call to `f` with matching arguments. Mismatches go into
    /// the call's report. After a wrong function the call is derailed: later callbacks get neutral
    /// answers and no further reports (the first divergence is the one that matters).
    unsafe fn expect(f: Fn, args: Enc) -> Option<Query> {
        let c = ctx();
        if c.derailed {
            return None;
        }
        let Some(q) = c.expected.get(c.cursor).cloned() else {
            c.report.logic.push(format!("extra query: {} called after all {} recorded queries", fn_name(f as u16), c.expected.len()));
            c.derailed = true;
            return None;
        };
        c.cursor += 1;
        if q.fn_id != f as u16 {
            c.report.logic.push(format!(
                "wrong query: ordinal {} recorded {}, called {}",
                q.ordinal,
                fn_name(q.fn_id),
                fn_name(f as u16)
            ));
            c.derailed = true;
            return None;
        }
        if q.args != args.0 {
            let place = format!("query {} {}", q.ordinal, fn_name(q.fn_id));
            match (compare::decode_args(q.fn_id, &q.args), compare::decode_args(q.fn_id, &args.0)) {
                (Some(e), Some(a)) => {
                    let d = compare::diff(&e, &a);
                    if !d.is_empty() && d.iter().all(|x| x.is_numeric()) {
                        c.report.answered_under_drift += 1;
                    }
                    c.report.diffs.extend(d.into_iter().map(|x| (place.clone(), x)));
                }
                _ => c.report.logic.push(format!("undecodable arguments: {place}")),
            }
        }
        Some(q)
    }

    // ---- helpers mirroring the spy's encoders (src/ffi_pm.rs) ----

    unsafe fn vec3(p: *const f32) -> [f32; 3] {
        if p.is_null() { [f32::NAN; 3] } else { [*p, *p.add(1), *p.add(2)] }
    }
    unsafe fn opt_vec3(p: *const f32) -> Option<[f32; 3]> {
        (!p.is_null()).then(|| vec3(p))
    }
    unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a [u8]> {
        (!p.is_null()).then(|| CStr::from_ptr(p).to_bytes())
    }
    unsafe fn physref(e: &mut Enc, pe: *const u8) {
        let c = ctx();
        let a = pe as usize;
        for (list, base, max) in [(0u8, L::PHYSENTS, L::MAX_PHYSENTS), (1, L::MOVEENTS, L::MAX_MOVEENTS), (2, L::VISENTS, L::MAX_PHYSENTS)] {
            let start = c.pm as usize + base;
            if !pe.is_null() && a >= start && a < start + max * L::PHYSENT_SIZE && (a - start) % L::PHYSENT_SIZE == 0 {
                pmq::enc_physref(e, Some((list, ((a - start) / L::PHYSENT_SIZE) as u32)), a as u32);
                return;
            }
        }
        pmq::enc_physref(e, None, a as u32);
    }
    /// A model pointer is a recorded raw value copied from a physent: its name and type come from
    /// the recorded entity lists.
    unsafe fn modelref(e: &mut Enc, m: *const u8) {
        e.u32(m as u32);
        if m.is_null() {
            e.str(None).i32(-1);
            return;
        }
        let c = ctx();
        let found = c.ents.iter().flatten().find(|x| x.raw.len() >= L::PHYSENT_MODEL + 4 && u32::from_le_bytes(x.raw[L::PHYSENT_MODEL..L::PHYSENT_MODEL + 4].try_into().unwrap()) == m as u32);
        match found {
            Some(x) => e.str(x.model_name.as_deref()).i32(x.model_type),
            None => e.str(None).i32(-1),
        };
    }
    unsafe fn hullref(e: &mut Enc, h: *const u8) {
        let c = ctx();
        match c.hulls.iter().find(|x| x.0.as_ptr() == h) {
            Some((buf, raw, handle)) => {
                e.u32(*raw).i32(*handle).u8(1).bytes(&buf[L::HULL_DATA]);
            }
            None if h.is_null() => {
                e.u32(0).i32(-1).u8(0);
            }
            None => {
                e.u32(h as u32).i32(-1).u8(0);
            }
        }
    }
    fn rec_ptr_of(buf: *const u8) -> u32 {
        unsafe { ctx() }.files.iter().find(|x| x.0.as_ptr() == buf).map_or(buf as u32, |x| x.1)
    }
    unsafe fn keep_str(s: Option<&[u8]>) -> *const c_char {
        match s {
            None => core::ptr::null(),
            Some(b) => {
                let c = ctx();
                c.strings.push(CString::new(b.to_vec()).unwrap_or_default());
                c.strings.last().unwrap().as_ptr()
            }
        }
    }
    unsafe fn put_trace(dst: *mut u8, src: Option<&[u8]>) {
        if let (false, Some(t)) = (dst.is_null(), src) {
            core::ptr::copy_nonoverlapping(t.as_ptr(), dst, t.len().min(68));
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct PmTrace([u32; 17]);

    fn neutral_trace(end: [f32; 3]) -> PmTrace {
        let mut t = [0u32; 17];
        t[4] = 1.0f32.to_bits();
        for i in 0..3 {
            t[5 + i] = end[i].to_bits();
        }
        t[12] = (-1i32) as u32;
        PmTrace(t)
    }

    // ---- the callbacks: argument check, then the recorded answer ----

    unsafe extern "C" fn q_info_value_for_key(s: *const c_char, key: *const c_char) -> *const c_char {
        let mut a = Enc::default();
        a.str(cstr(s)).str(cstr(key));
        match expect(Fn::InfoValueForKey, a) {
            Some(q) => keep_str(pmq::Dec(&q.result).str().flatten()),
            None => keep_str(Some(b"")),
        }
    }
    unsafe extern "C" fn q_particle(origin: *const f32, color: c_int, life: f32, zpos: c_int, zvel: c_int) {
        let mut a = Enc::default();
        a.opt_vec3(opt_vec3(origin)).i32(color).f32(life).i32(zpos).i32(zvel);
        expect(Fn::Particle, a);
    }
    unsafe extern "C" fn q_test_player_position(pos: *mut f32, ptrace: *mut u8) -> c_int {
        let mut a = Enc::default();
        a.vec3(vec3(pos)).u8(!ptrace.is_null() as u8);
        let Some(q) = expect(Fn::TestPlayerPosition, a) else { return -1 };
        let mut d = pmq::Dec(&q.result);
        let r = d.i32().unwrap_or(-1);
        put_trace(ptrace, d.take(68));
        r
    }
    unsafe fn con(f: Fn, fmt: *const c_char) {
        let mut a = Enc::default();
        a.str(cstr(fmt));
        expect(f, a);
    }
    // Variadic in C. On i386, cdecl lets the callee read only the first arguments. On wasm, a
    // variadic call passes one extra pointer to the argument area, and an indirect call traps
    // unless the callee's signature has it too.
    unsafe extern "C" fn q_con_nprintf(_idx: c_int, fmt: *const c_char, #[cfg(target_os = "emscripten")] _va: *mut c_void) {
        con(Fn::ConNPrintf, fmt)
    }
    unsafe extern "C" fn q_con_dprintf(fmt: *const c_char, #[cfg(target_os = "emscripten")] _va: *mut c_void) {
        con(Fn::ConDPrintf, fmt)
    }
    unsafe extern "C" fn q_con_printf(fmt: *const c_char, #[cfg(target_os = "emscripten")] _va: *mut c_void) {
        con(Fn::ConPrintf, fmt)
    }
    unsafe extern "C" fn q_sys_float_time() -> f64 {
        match expect(Fn::SysFloatTime, Enc::default()) {
            Some(q) => q.result.get(..8).map_or(0.0, |b| f64::from_le_bytes(b.try_into().unwrap())),
            None => 0.0,
        }
    }
    unsafe extern "C" fn q_stuck_touch(hitent: c_int, ptrace: *mut u8) {
        let mut a = Enc::default();
        a.i32(hitent).u8(!ptrace.is_null() as u8);
        if !ptrace.is_null() {
            a.bytes(core::slice::from_raw_parts(ptrace, 68));
        }
        expect(Fn::StuckTouch, a);
        // The engine's callback is not only a notification: it appends the trace to the touch list
        // of the player-move state (Xash `engine/common/pm_trace.c:849-864`). Reproduce that, as
        // any world backend must: skip an entity already touched, stop at MAX_PHYSENTS, copy the
        // velocity into the trace's deltavelocity, set its ent, append.
        let pm = ctx().pm;
        if ptrace.is_null() {
            return;
        }
        let numtouch = core::ptr::read_unaligned(pm.add(pm::NUMTOUCH) as *const i32);
        for i in 0..numtouch.max(0) as usize {
            let ent = core::ptr::read_unaligned(pm.add(L::TOUCHINDEX + i * L::PMTRACE_SIZE + L::PMTRACE_ENT) as *const i32);
            if ent == hitent {
                return;
            }
        }
        if numtouch as usize >= L::MAX_PHYSENTS {
            return;
        }
        core::ptr::copy_nonoverlapping(pm.add(pm::H_VELOCITY), ptrace.add(PMTRACE_DELTAVELOCITY), 12);
        core::ptr::write_unaligned(ptrace.add(L::PMTRACE_ENT) as *mut i32, hitent);
        core::ptr::copy_nonoverlapping(ptrace, pm.add(L::TOUCHINDEX + numtouch as usize * L::PMTRACE_SIZE), L::PMTRACE_SIZE);
        core::ptr::write_unaligned(pm.add(pm::NUMTOUCH) as *mut i32, numtouch + 1);
    }
    /// `offsetof(pmtrace_t, deltavelocity)` (i386; `compare::decode_pmtrace` uses the same layout).
    const PMTRACE_DELTAVELOCITY: usize = 52;
    unsafe extern "C" fn q_point_contents(p: *mut f32, truecontents: *mut c_int) -> c_int {
        let mut a = Enc::default();
        a.vec3(vec3(p)).u8(!truecontents.is_null() as u8);
        let Some(q) = expect(Fn::PointContents, a) else { return -1 };
        let mut d = pmq::Dec(&q.result);
        let r = d.i32().unwrap_or(-1);
        if let (false, Some(t)) = (truecontents.is_null(), d.i32()) {
            *truecontents = t;
        }
        r
    }
    unsafe extern "C" fn q_true_point_contents(p: *mut f32) -> c_int {
        let mut a = Enc::default();
        a.vec3(vec3(p));
        expect(Fn::TruePointContents, a).and_then(|q| pmq::Dec(&q.result).i32()).unwrap_or(-1)
    }
    unsafe extern "C" fn q_hull_point_contents(hull: *mut u8, num: c_int, p: *mut f32) -> c_int {
        let mut a = Enc::default();
        hullref(&mut a, hull);
        a.i32(num).vec3(vec3(p));
        expect(Fn::HullPointContents, a).and_then(|q| pmq::Dec(&q.result).i32()).unwrap_or(-1)
    }
    unsafe extern "C" fn q_player_trace(start: *mut f32, end: *mut f32, flags: c_int, ignore_pe: c_int) -> PmTrace {
        let mut a = Enc::default();
        a.vec3(vec3(start)).vec3(vec3(end)).i32(flags).i32(ignore_pe);
        match expect(Fn::PlayerTrace, a) {
            Some(q) if q.result.len() == 68 => {
                let mut t = [0u32; 17];
                for (i, w) in t.iter_mut().enumerate() {
                    *w = u32::from_le_bytes(q.result[i * 4..i * 4 + 4].try_into().unwrap());
                }
                PmTrace(t)
            }
            _ => neutral_trace(vec3(end)),
        }
    }
    unsafe extern "C" fn q_trace_line(start: *mut f32, end: *mut f32, flags: c_int, usehull: c_int, ignore_pe: c_int) -> *mut u8 {
        let mut a = Enc::default();
        a.vec3(vec3(start)).vec3(vec3(end)).i32(flags).i32(usehull).i32(ignore_pe);
        let c = ctx();
        match expect(Fn::TraceLine, a) {
            Some(q) => {
                let mut d = pmq::Dec(&q.result);
                if d.u8() != Some(1) {
                    return core::ptr::null_mut();
                }
                put_trace(c.trace_buf.as_mut_ptr(), d.take(68));
            }
            None => {
                let t = neutral_trace(vec3(end));
                core::ptr::copy_nonoverlapping(t.0.as_ptr() as *const u8, c.trace_buf.as_mut_ptr(), 68);
            }
        }
        c.trace_buf.as_mut_ptr()
    }
    unsafe extern "C" fn q_random_long(lo: c_int, hi: c_int) -> c_int {
        let mut a = Enc::default();
        a.i32(lo).i32(hi);
        expect(Fn::RandomLong, a).and_then(|q| pmq::Dec(&q.result).i32()).unwrap_or(lo)
    }
    unsafe extern "C" fn q_random_float(lo: f32, hi: f32) -> f32 {
        let mut a = Enc::default();
        a.f32(lo).f32(hi);
        expect(Fn::RandomFloat, a).and_then(|q| pmq::Dec(&q.result).f32()).unwrap_or(lo)
    }
    unsafe extern "C" fn q_get_model_type(m: *mut u8) -> c_int {
        let mut a = Enc::default();
        modelref(&mut a, m);
        expect(Fn::GetModelType, a).and_then(|q| pmq::Dec(&q.result).i32()).unwrap_or(-1)
    }
    unsafe extern "C" fn q_get_model_bounds(m: *mut u8, mins: *mut f32, maxs: *mut f32) {
        let mut a = Enc::default();
        modelref(&mut a, m);
        let Some(q) = expect(Fn::GetModelBounds, a) else { return };
        let mut d = pmq::Dec(&q.result);
        for dst in [mins, maxs] {
            if d.u8() == Some(1) {
                for i in 0..3 {
                    let v = d.f32().unwrap_or(0.0);
                    if !dst.is_null() {
                        *dst.add(i) = v;
                    }
                }
            }
        }
    }
    unsafe extern "C" fn q_hull_for_bsp(pe: *mut u8, offset: *mut f32) -> *mut u8 {
        let mut a = Enc::default();
        physref(&mut a, pe);
        let c = ctx();
        let Some(q) = expect(Fn::HullForBsp, a) else {
            c.hulls.push((Box::new([0; 40]), 0, -1));
            return c.hulls.last_mut().unwrap().0.as_mut_ptr();
        };
        let mut d = pmq::Dec(&q.result);
        let (raw, _handle, present) = (d.u32().unwrap_or(0), d.i32(), d.u8());
        let mut buf = Box::new([0u8; 40]);
        if present == Some(1) {
            if let Some(data) = d.take(L::HULL_DATA.len()) {
                buf[L::HULL_DATA].copy_from_slice(data);
            }
        }
        if d.u8() == Some(1) {
            for i in 0..3 {
                let v = d.f32().unwrap_or(0.0);
                if !offset.is_null() {
                    *offset.add(i) = v;
                }
            }
        }
        if present != Some(1) {
            return core::ptr::null_mut();
        }
        c.hulls.push((buf, raw, q.ordinal as i32));
        c.hulls.last_mut().unwrap().0.as_mut_ptr()
    }
    unsafe extern "C" fn q_trace_model(pe: *mut u8, start: *mut f32, end: *mut f32, trace: *mut u8) -> f32 {
        let mut a = Enc::default();
        physref(&mut a, pe);
        a.vec3(vec3(start)).vec3(vec3(end)).u8(!trace.is_null() as u8);
        let Some(q) = expect(Fn::TraceModel, a) else { return 1.0 };
        let mut d = pmq::Dec(&q.result);
        let r = d.f32().unwrap_or(1.0);
        if let (false, Some(t)) = (trace.is_null(), d.take(L::TRACE_T_SIZE)) {
            core::ptr::copy_nonoverlapping(t.as_ptr(), trace, L::TRACE_T_SIZE);
        }
        r
    }
    unsafe extern "C" fn q_com_file_size(name: *const c_char) -> c_int {
        let mut a = Enc::default();
        a.str(cstr(name));
        expect(Fn::ComFileSize, a).and_then(|q| pmq::Dec(&q.result).i32()).unwrap_or(-1)
    }
    unsafe extern "C" fn q_com_load_file(path: *const c_char, usehunk: c_int, plen: *mut c_int) -> *mut u8 {
        let mut a = Enc::default();
        a.str(cstr(path)).i32(usehunk).u8(!plen.is_null() as u8);
        let Some(q) = expect(Fn::ComLoadFile, a) else { return core::ptr::null_mut() };
        let mut d = pmq::Dec(&q.result);
        let (raw, len) = (d.u32().unwrap_or(0), d.i32().unwrap_or(-1));
        if !plen.is_null() {
            *plen = len;
        }
        if raw == 0 {
            return core::ptr::null_mut();
        }
        // The movement code reads the file only through memfgets, which is answered from the
        // recording; the buffer only has to be a distinct, valid address.
        let c = ctx();
        c.files.push((vec![0u8; len.max(1) as usize].into_boxed_slice(), raw));
        c.files.last_mut().unwrap().0.as_mut_ptr()
    }
    unsafe extern "C" fn q_com_free_file(buf: *mut u8) {
        let mut a = Enc::default();
        a.u32(rec_ptr_of(buf));
        expect(Fn::ComFreeFile, a);
    }
    unsafe extern "C" fn q_memfgets(mem: *mut u8, size: c_int, pos: *mut c_int, buf: *mut c_char, bufsize: c_int) -> *mut c_char {
        let mut a = Enc::default();
        a.u32(rec_ptr_of(mem)).i32(size).i32(if pos.is_null() { -1 } else { *pos }).i32(bufsize);
        let Some(q) = expect(Fn::Memfgets, a) else { return core::ptr::null_mut() };
        let mut d = pmq::Dec(&q.result);
        let (present, newpos, line) = (d.u8(), d.i32(), d.str().flatten());
        if let (false, Some(p)) = (pos.is_null(), newpos) {
            *pos = p;
        }
        if present != Some(1) || buf.is_null() {
            return core::ptr::null_mut();
        }
        let line = line.unwrap_or_default();
        let n = line.len().min(bufsize.max(1) as usize - 1);
        core::ptr::copy_nonoverlapping(line.as_ptr(), buf as *mut u8, n);
        *buf.add(n) = 0;
        buf
    }
    unsafe extern "C" fn q_play_sound(channel: c_int, sample: *const c_char, volume: f32, attenuation: f32, flags: c_int, pitch: c_int) {
        let mut a = Enc::default();
        a.i32(channel).str(cstr(sample)).f32(volume).f32(attenuation).i32(flags).i32(pitch);
        expect(Fn::PlaySound, a);
    }
    unsafe extern "C" fn q_trace_texture(ground: c_int, start: *mut f32, end: *mut f32) -> *const c_char {
        let mut a = Enc::default();
        a.i32(ground).vec3(vec3(start)).vec3(vec3(end));
        match expect(Fn::TraceTexture, a) {
            Some(q) => keep_str(pmq::Dec(&q.result).str().flatten()),
            None => core::ptr::null(),
        }
    }
    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn q_playback_event_full(
        flags: c_int, client: c_int, event: u16, delay: f32, origin: *mut f32, angles: *mut f32,
        f1: f32, f2: f32, i1: c_int, i2: c_int, b1: c_int, b2: c_int,
    ) {
        let mut a = Enc::default();
        a.i32(flags).i32(client).u16(event).f32(delay).opt_vec3(opt_vec3(origin)).opt_vec3(opt_vec3(angles));
        a.f32(f1).f32(f2).i32(i1).i32(i2).i32(b1).i32(b2);
        expect(Fn::PlaybackEventFull, a);
    }
    /// The `*Ex` callbacks and `PM_TraceSurface`: ReGameDLL's movement code never calls them
    /// (`docs/movement-coverage.md`), so the recordings have none. A call is reported, not answered.
    unsafe fn unsupported(f: Fn) {
        let c = ctx();
        if !c.derailed {
            c.report.logic.push(format!("unsupported callback: {} (not in any recording so far)", fn_name(f as u16)));
            c.derailed = true;
        }
    }
    unsafe extern "C" fn q_player_trace_ex(start: *mut f32, end: *mut f32, _flags: c_int, _filter: usize) -> PmTrace {
        let _ = start;
        unsupported(Fn::PlayerTraceEx);
        neutral_trace(vec3(end))
    }
    unsafe extern "C" fn q_test_player_position_ex(_pos: *mut f32, _ptrace: *mut u8, _filter: usize) -> c_int {
        unsupported(Fn::TestPlayerPositionEx);
        -1
    }
    unsafe extern "C" fn q_trace_line_ex(_s: *mut f32, end: *mut f32, _f: c_int, _u: c_int, _filter: usize) -> *mut u8 {
        unsupported(Fn::TraceLineEx);
        let c = ctx();
        let t = neutral_trace(vec3(end));
        core::ptr::copy_nonoverlapping(t.0.as_ptr() as *const u8, c.trace_buf.as_mut_ptr(), 68);
        c.trace_buf.as_mut_ptr()
    }
    unsafe extern "C" fn q_trace_surface(_g: c_int, _s: *mut f32, _e: *mut f32) -> *mut c_void {
        unsupported(Fn::TraceSurface);
        core::ptr::null_mut()
    }

    fn hooks() -> [usize; 30] {
        [
            q_info_value_for_key as *const () as usize,
            q_particle as *const () as usize,
            q_test_player_position as *const () as usize,
            q_con_nprintf as *const () as usize,
            q_con_dprintf as *const () as usize,
            q_con_printf as *const () as usize,
            q_sys_float_time as *const () as usize,
            q_stuck_touch as *const () as usize,
            q_point_contents as *const () as usize,
            q_true_point_contents as *const () as usize,
            q_hull_point_contents as *const () as usize,
            q_player_trace as *const () as usize,
            q_trace_line as *const () as usize,
            q_random_long as *const () as usize,
            q_random_float as *const () as usize,
            q_get_model_type as *const () as usize,
            q_get_model_bounds as *const () as usize,
            q_hull_for_bsp as *const () as usize,
            q_trace_model as *const () as usize,
            q_com_file_size as *const () as usize,
            q_com_load_file as *const () as usize,
            q_com_free_file as *const () as usize,
            q_memfgets as *const () as usize,
            q_play_sound as *const () as usize,
            q_trace_texture as *const () as usize,
            q_playback_event_full as *const () as usize,
            q_player_trace_ex as *const () as usize,
            q_test_player_position_ex as *const () as usize,
            q_trace_line_ex as *const () as usize,
            q_trace_surface as *const () as usize,
        ]
    }

    // ---- one call ----

    unsafe fn wr(p: *mut u8, off: usize, b: &[u8]) {
        core::ptr::copy_nonoverlapping(b.as_ptr(), p.add(off), b.len());
    }
    unsafe fn wr_i32(p: *mut u8, off: usize, v: i32) {
        wr(p, off, &v.to_le_bytes());
    }

    struct Lib {
        pm_init: unsafe extern "C" fn(*mut u8),
        pm_move: unsafe extern "C" fn(*mut u8, c_int),
        stuck_last: *mut u8,
    }

    const STUCK_LAST_BYTES: usize = 256;

    unsafe fn replay(lib: &Lib, pmbuf: *mut u8, movevars: *mut u8, call: &RecCall) -> CallReport {
        let b = &call.before;
        let mut report = CallReport { seq: call.seq, ..Default::default() };
        // The state: everything STATE_BEFORE and ENTITIES hold, at the measured offsets.
        wr(pmbuf, 0, &b.head);
        for (list, base, count_off) in [(0usize, L::PHYSENTS, None), (1, L::MOVEENTS, Some(pm::NUMMOVEENT)), (2, L::VISENTS, Some(pm::NUMVISENT))] {
            for (i, e) in call.ents[list].iter().enumerate() {
                wr(pmbuf, base + i * L::PHYSENT_SIZE, &e.raw);
            }
            if let Some(off) = count_off {
                wr_i32(pmbuf, off, if list == 1 { b.nummoveent } else { b.numvisent });
            }
        }
        wr(pmbuf, pm::CMD, &b.cmd);
        wr_i32(pmbuf, pm::NUMTOUCH, 0);
        wr(pmbuf, pm::PHYSINFO, &b.physinfo);
        wr(movevars, 0, &b.movevars);
        core::ptr::write_unaligned(pmbuf.add(pm::MOVEVARS_PTR) as *mut usize, movevars as usize);
        wr(pmbuf, pm::PLAYER_MINS, &b.hulls);
        wr_i32(pmbuf, L::RUNFUNCS, b.runfuncs);
        for (i, h) in hooks().iter().enumerate() {
            core::ptr::write_unaligned(pmbuf.add(pmq::FNS[i].3) as *mut usize, *h);
        }
        // Hidden state the spy can read: check that the library's own copy evolved like the
        // recording, then set it from the recording (resync).
        if let (false, Some((_, rec))) = (lib.stuck_last.is_null(), call.game_state.iter().find(|g| g.0 == "rgStuckLast")) {
            let mine = core::slice::from_raw_parts(lib.stuck_last, STUCK_LAST_BYTES);
            if mine != rec.as_slice() {
                report.logic.push("hidden state: rgStuckLast differs from the recording before the call (resynced)".into());
                core::ptr::copy_nonoverlapping(rec.as_ptr(), lib.stuck_last, STUCK_LAST_BYTES);
            }
        }
        let nested = call.queries.iter().filter(|q| q.depth != 0).count();
        if nested != 0 {
            report.logic.push(format!("unsupported: {nested} nested filter queries in the recording"));
        }
        CTX = Some(Ctx {
            expected: call.queries.iter().filter(|q| q.depth == 0).cloned().collect(),
            cursor: 0,
            derailed: false,
            report,
            pm: pmbuf,
            ents: call.ents.clone(),
            hulls: Vec::new(),
            files: Vec::new(),
            strings: Vec::new(),
            trace_buf: Box::new([0; 68]),
        });
        if call.entry == 0 {
            (lib.pm_init)(pmbuf);
        } else {
            (lib.pm_move)(pmbuf, call.server);
        }
        #[allow(static_mut_refs)]
        let c = CTX.take().unwrap();
        let mut report = c.report;
        if !c.derailed && c.cursor < c.expected.len() {
            report.logic.push(format!(
                "missing queries: {} recorded queries not called, the first is {} (ordinal {})",
                c.expected.len() - c.cursor,
                fn_name(c.expected[c.cursor].fn_id),
                c.expected[c.cursor].ordinal
            ));
        }
        // The results: player state and touch list. After a wrong or extra query the later answers
        // were neutral stand-ins, so the end state says nothing about the arithmetic: not compared.
        if c.derailed {
            report.logic.push("state after the divergence not compared (later queries got neutral answers)".into());
            return report;
        }
        let head = core::slice::from_raw_parts(pmbuf, pm::HEAD);
        if head != call.after.head.as_slice() {
            let d = compare::diff(&compare::decode_head(&call.after.head), &compare::decode_head(head));
            report.diffs.extend(d.into_iter().map(|x| ("state".to_string(), x)));
        }
        let numtouch = core::ptr::read_unaligned(pmbuf.add(pm::NUMTOUCH) as *const i32);
        if numtouch != call.after.numtouch {
            report.logic.push(format!("touch count: recorded {}, replayed {numtouch}", call.after.numtouch));
        } else {
            let n = (numtouch.max(0) as usize).min(L::MAX_TOUCH);
            let mine = core::slice::from_raw_parts(pmbuf.add(L::TOUCHINDEX), n * L::PMTRACE_SIZE);
            if mine != call.after.touches.as_slice() {
                for i in 0..n {
                    let r = i * L::PMTRACE_SIZE..(i + 1) * L::PMTRACE_SIZE;
                    let (mut e, mut a) = (Vec::new(), Vec::new());
                    compare::decode_pmtrace("trace", &call.after.touches[r.clone()], &mut e);
                    compare::decode_pmtrace("trace", &mine[r], &mut a);
                    for x in compare::diff(&e, &a) {
                        report.diffs.push((format!("touch[{i}]"), x));
                    }
                }
            }
        }
        report
    }

    // ---- driver ----

    fn sha256_hex(b: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    pub fn main() -> i32 {
        let mut args = std::env::args().skip(1);
        let (mut lib_path, mut stream_path, mut report_path, mut tsv_path, mut name) = (None, None, None, None, None);
        let (mut keep, mut max_calls) = (20usize, usize::MAX);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--lib" => lib_path = args.next(),
                "--stream" => stream_path = args.next(),
                "--report" => report_path = args.next(),
                "--tsv" => tsv_path = args.next(),
                "--name" => name = args.next(),
                "--keep" => keep = args.next().and_then(|v| v.parse().ok()).unwrap_or(keep),
                "--max-calls" => max_calls = args.next().and_then(|v| v.parse().ok()).unwrap_or(max_calls),
                _ => {
                    eprintln!("unknown argument {a}; usage in the source header");
                    return 2;
                }
            }
        }
        let (Some(lib_path), Some(stream_path)) = (lib_path, stream_path) else {
            eprintln!("usage: pm-replay --lib <cs_server.so> --stream <pmove-v2.bin> [--report f.md] [--tsv f.tsv] [--keep n] [--max-calls n]");
            return 2;
        };
        let lib_bytes = match std::fs::read(&lib_path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{lib_path}: {e}");
                return 2;
            }
        };
        let data = match std::fs::read(&stream_path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{stream_path}: {e}");
                return 2;
            }
        };
        let shown = name.unwrap_or_else(|| stream_path.clone());
        unsafe { run(&lib_path, &sha256_hex(&lib_bytes), &shown, &data, report_path, tsv_path, keep, max_calls) }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn run(lib_path: &str, lib_sha: &str, stream_path: &str, data: &[u8], report_path: Option<String>, tsv_path: Option<String>, keep: usize, max_calls: usize) -> i32 {
        let env_before = fpenv::read();
        #[cfg(target_os = "linux")]
        let (give, api, stuck_last) = {
            let cpath = CString::new(lib_path).unwrap();
            let h = dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_LOCAL);
            if h.is_null() {
                eprintln!("dlopen {lib_path}: {}", CStr::from_ptr(dlerror()).to_string_lossy());
                return 2;
            }
            let sym = |n: &CStr| dlsym(h, n.as_ptr());
            // ReGameDLL exports GetEntityAPI only (`dlls/cbase.cpp:275`; its GetEntityAPI2 is not exported).
            (sym(c"GiveFnptrsToDll"), sym(c"GetEntityAPI"), sym(c"rgStuckLast") as *mut u8)
        };
        #[cfg(target_os = "emscripten")]
        let (give, api, stuck_last) =
            (GiveFnptrsToDll as *mut c_void, GetEntityAPI as *mut c_void, core::ptr::addr_of_mut!(rgStuckLast) as *mut u8);
        if give.is_null() || api.is_null() {
            eprintln!("{lib_path}: GiveFnptrsToDll or GetEntityAPI not exported");
            return 2;
        }
        let (table, mut globals) = make_world();
        let give: unsafe extern "C" fn(*const usize, *mut u8) = core::mem::transmute(give);
        give(table.as_ptr(), globals.as_mut_ptr());
        let api: unsafe extern "C" fn(*mut usize, c_int) -> c_int = core::mem::transmute(api);
        let mut dll = [0usize; 64];
        if api(dll.as_mut_ptr(), 140) == 0 {
            eprintln!("GetEntityAPI refused interface version 140");
            return 2;
        }
        let slot = |n: &str| names::DLL_FUNCS.iter().position(|x| *x == n).unwrap();
        let (pm_move, pm_init) = (dll[slot("pfnPM_Move")], dll[slot("pfnPM_Init")]);
        if pm_move == 0 || pm_init == 0 {
            eprintln!("the library's function table has no PM_Move or PM_Init");
            return 2;
        }
        let lib = Lib { pm_init: core::mem::transmute::<usize, unsafe extern "C" fn(*mut u8)>(pm_init), pm_move: core::mem::transmute::<usize, unsafe extern "C" fn(*mut u8, c_int)>(pm_move), stuck_last };
        let after_load = TRAPS.iter().map(|t| t.load(Ordering::Relaxed)).collect::<Vec<_>>();
        let env_loaded = fpenv::read();

        let pmbuf = Box::leak(vec![0u8; pm::SIZE].into_boxed_slice()).as_mut_ptr();
        let movevars = Box::leak(vec![0u8; pm::MOVEVARS_SIZE].into_boxed_slice()).as_mut_ptr();
        let mut stats = Stats::new(keep);
        let mut segment = String::from("(before the first mark)");
        let mut seg_class: BTreeMap<String, [u64; 3]> = BTreeMap::new();
        // Per segment: largest absolute difference of velocity, origin, view height, punch angle
        // (numeric calls only: a call that took another path is counted as logic, not measured).
        let mut seg_err: BTreeMap<String, [f64; 4]> = BTreeMap::new();
        let mut seg_order: Vec<String> = Vec::new();
        let mut info = Vec::new();
        let mut tsv = String::from("seq\tentry\tplayer\tsegment\tclass\tdiffs\tmax_ulp\tfirst\n");
        let (mut n, mut moves, mut inits) = (0usize, 0u64, 0u64);
        let mut env_changes = Vec::new();
        let mut last_env = (env_loaded.0, env_loaded.1 & !0x3f);
        let mut it = stream::events(data);
        for ev in it.by_ref() {
            match ev {
                Event::Info(t) => info.push(t),
                Event::Mark(_, l) => segment = l,
                Event::ClientCommand(..) => {}
                Event::Call(c) => {
                    if n >= max_calls {
                        break;
                    }
                    n += 1;
                    if c.entry == 0 { inits += 1 } else { moves += 1 }
                    let r = replay(&lib, pmbuf, movevars, &c);
                    let e = fpenv::read();
                    if (e.0, e.1 & !0x3f) != last_env {
                        last_env = (e.0, e.1 & !0x3f);
                        env_changes.push(format!("after call {}: {}", c.seq, fpenv::describe(e.0, e.1)));
                    }
                    let class = r.class();
                    let max_ulp = r.diffs.iter().filter_map(|d| d.1.ulp).filter(|&u| u != u64::MAX).max().unwrap_or(0);
                    let first = r.logic.first().cloned().or_else(|| r.diffs.first().map(|d| format!("{}: {}", d.0, d.1.name))).unwrap_or_default();
                    let _ = writeln!(tsv, "{}\t{}\t{}\t{}\t{:?}\t{}\t{}\t{}", c.seq, c.entry, c.player_index, segment, class, r.diffs.len() + r.logic.len(), max_ulp, first.replace('\t', " "));
                    let sc = seg_class.entry(segment.clone()).or_default();
                    sc[class as usize] += 1;
                    if !seg_order.contains(&segment) {
                        seg_order.push(segment.clone());
                    }
                    if class == CallClass::Numeric {
                        let e = seg_err.entry(segment.clone()).or_default();
                        for (place, d) in &r.diffs {
                            let k = match (place.as_str(), d.name.split('[').next().unwrap_or("")) {
                                ("state", "velocity") => 0,
                                ("state", "origin") => 1,
                                ("state", "view_ofs") => 2,
                                ("state", "punchangle") => 3,
                                _ => continue,
                            };
                            e[k] = e[k].max(d.abs.unwrap_or(0.0));
                        }
                    }
                    stats.add(&r, &segment);
                }
            }
        }
        let traps: Vec<String> = TRAPS
            .iter()
            .enumerate()
            .filter(|(i, t)| t.load(Ordering::Relaxed) > after_load[*i])
            .map(|(i, t)| format!("{} ({}x)", names::ENGINE_FUNCS[i], t.load(Ordering::Relaxed) - after_load[i]))
            .collect();

        // ---- report ----
        let mut md = String::new();
        let rec_ref = info.iter().flat_map(|t| t.lines()).find_map(|l| l.strip_prefix("reference=")).unwrap_or("not labelled (recorded before labels existed: x87-original)");
        let rec_env: Vec<&str> = info.iter().flat_map(|t| t.lines()).filter(|l| l.starts_with("fpenv")).collect();
        let _ = writeln!(md, "# pm-replay report\n");
        let _ = writeln!(md, "- library: `{}`, sha256 `{lib_sha}`", lib_path.rsplit('/').next().unwrap_or(lib_path));
        let _ = writeln!(md, "- stream: `{stream_path}`, recorded by reference `{rec_ref}`");
        let _ = writeln!(md, "- calls replayed: {n} ({inits} `PM_Init`, {moves} `PM_Move`){}", it.error.as_ref().map(|e| format!("; stream error: {e}")).unwrap_or_default());
        let _ = writeln!(md, "- floating-point environment of the replay: before loading {}; after loading {}{}", fpenv::describe(env_before.0, env_before.1), fpenv::describe(env_loaded.0, env_loaded.1), if env_changes.is_empty() { "; unchanged during the replay".to_string() } else { format!("; CHANGED: {}", env_changes.join("; ")) });
        let _ = writeln!(md, "- floating-point environment in the recording: {}", if rec_env.is_empty() { "not recorded (stream older than the fpenv lines)".to_string() } else { rec_env.join("; ") });
        let _ = writeln!(md, "- engine calls outside the movement callbacks: `pfnPEntityOfEntIndex` {}x (player lookup){}", ENT_LOOKUPS.load(Ordering::Relaxed), if traps.is_empty() { "; no other engine function called".to_string() } else { format!("; UNEXPECTED: {}", traps.join(", ")) });
        let cls = |k: CallClass| stats.by_class.get(&k).copied().unwrap_or(0);
        let (exact, numeric, logic) = (cls(CallClass::Exact), cls(CallClass::Numeric), cls(CallClass::Logic));
        let strict = numeric == 0 && logic == 0 && traps.is_empty() && it.error.is_none() && n > 0;
        let _ = writeln!(md, "\n## Result: strict {}\n", if strict { "PASS (every call bit-for-bit equal)" } else { "FAIL" });
        let _ = writeln!(md, "| Class | Calls |\n|---|---:|\n| exact | {exact} |\n| numeric (only float values differ) | {numeric} |\n| logic (a branch, query, integer or count differs) | {logic} |");
        let _ = writeln!(md, "\nQueries answered from the recording although their float arguments differed: {}.", stats.answered_under_drift);
        if !seg_class.is_empty() && (numeric > 0 || logic > 0) {
            let _ = writeln!(md, "\n## Per segment (MARK label, in stream order)\n\nLargest absolute differences in the state after numeric calls (units: game units, units/s, degrees).\n");
            let _ = writeln!(md, "| Segment | exact | numeric | logic | velocity | origin | view_ofs | punchangle |\n|---|---:|---:|---:|---:|---:|---:|---:|");
            for s in &seg_order {
                let c = seg_class[s];
                let e = seg_err.get(s).copied().unwrap_or_default();
                let f = |x: f64| if x == 0.0 { "0".to_string() } else { format!("{x:.2e}") };
                let _ = writeln!(md, "| {s} | {} | {} | {} | {} | {} | {} | {} |", c[0], c[1], c[2], f(e[0]), f(e[1]), f(e[2]), f(e[3]));
            }
        }
        if !stats.fields.is_empty() {
            let _ = writeln!(md, "\n## Numeric differences per field\n\nULP: distance in representable `f32` values. Histogram buckets: {}.\n", compare::BUCKETS.join(", "));
            let _ = writeln!(md, "| Field | Times | Max ULP | Max abs error | Histogram | Worst (seq: recorded / replayed) |\n|---|---:|---:|---:|---|---|");
            let mut v: Vec<_> = stats.fields.iter().collect();
            v.sort_by_key(|f| core::cmp::Reverse(f.1.count));
            for (k, s) in v {
                let w = s.worst.as_ref().map(|w| format!("{}: {} / {}", w.0, w.1, w.2)).unwrap_or_default();
                let _ = writeln!(md, "| `{k}` | {} | {} | {:.3e} | {:?} | {w} |", s.count, s.max_ulp, s.max_abs, s.hist);
            }
        }
        if !stats.logic_kinds.is_empty() {
            let _ = writeln!(md, "\n## Logic differences by kind\n\n| Kind | Times |\n|---|---:|");
            for (k, c) in &stats.logic_kinds {
                let _ = writeln!(md, "| {k} | {c} |");
            }
        }
        if !stats.first_logic.is_empty() {
            let _ = writeln!(md, "\n## First logic calls (up to {keep})\n");
            for (seq, seg, lines) in &stats.first_logic {
                let _ = writeln!(md, "- seq {seq}, segment \"{seg}\":");
                for l in lines.iter().take(12) {
                    let _ = writeln!(md, "  - {l}");
                }
            }
        }
        match &report_path {
            Some(p) => {
                if let Err(e) = std::fs::write(p, &md) {
                    eprintln!("{p}: {e}");
                }
            }
            None => print!("{md}"),
        }
        if let Some(p) = tsv_path {
            let _ = std::fs::write(&p, &tsv);
        }
        eprintln!("{n} calls: {exact} exact, {numeric} numeric, {logic} logic; strict {}", if strict { "pass" } else { "FAIL" });
        if strict { 0 } else { 1 }
    }
}
