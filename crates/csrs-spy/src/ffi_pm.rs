// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: format v2 movement recording (`pmove-v2.bin`, see `pmq.rs` and `docs/pmove-format.md`).
//!
//! Around each `PM_Init` and `PM_Move` call, the 30 callback pointers in the engine's `playermove_t`
//! are replaced by the hooks below and restored afterwards. Each hook takes an ordinal when it is
//! entered, calls the engine's function, and records the arguments and the result. The `*Ex` traces
//! get a wrapped filter, so calls the engine makes back into the game during a trace are recorded too.
//! Nothing here changes a value passed between the engine and the game.
#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_int, c_void, CStr};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::pmq::{self, kind, layout as L, Class, Enc, Fn};
use crate::record::pm;

extern "C" {
    static mut csrs_spy_con_hook: usize;
    static mut csrs_spy_con_orig: [usize; 3];
    fn csrs_spy_con_0();
    fn csrs_spy_con_1();
    fn csrs_spy_con_2();
}

const CALLBACKS: usize = 30;
/// `rgStuckLast[MAX_CLIENTS][2]` of int, `pm_shared.cpp:6`, `const.h:36`.
const STUCK_LAST_BYTES: usize = 32 * 2 * 4;

/// The engine's callback pointers for the call in progress, by function id - 1.
static mut ORIG: [usize; CALLBACKS] = [0; CALLBACKS];
/// The `playermove_t` of the call in progress (null outside calls).
static mut CUR: *mut u8 = core::ptr::null_mut();
/// The game's filter for the `*Ex` query in progress.
static mut CUR_FILTER: usize = 0;
static mut STUCK_LAST: *const u8 = core::ptr::null();
/// The floating-point environment last written to the stream (x87 control word, MXCSR).
static mut FPENV: Option<(u16, u32)> = None;

/// Writes the floating-point environment to the stream when it differs from the last one written
/// (always for the first call). `when`: "before" or "after" the call.
unsafe fn note_fpenv(seq: u32, when: &str) {
    // MXCSR bits 0-5 are sticky exception flags that any inexact result sets: not part of the mode.
    let (cw, mx) = crate::fpenv::read();
    let now = (cw, mx & !0x3f);
    if FPENV != Some(now) {
        FPENV = Some(now);
        let default = if crate::fpenv::is_default(now.0, now.1) { "default" } else { "NOT default" };
        info(&format!("fpenv seq={seq} {when} call: {} ({default})\n", crate::fpenv::describe(now.0, now.1)));
    }
}

/// Per-call state. Locked only for short moments, never across a call into the engine or the game.
struct Call {
    buf: Vec<u8>,
    seq: u32,
    next_ordinal: u32,
    queries: u32,
    depth: u8,
    /// (hull pointer, ordinal of the PM_HullForBsp query that returned it)
    hulls: Vec<(usize, u32)>,
}

struct Stream {
    w: BufWriter<File>,
    seq: u32,
}

static CALL: Mutex<Option<Call>> = Mutex::new(None);
/// Sequence number of the last call recorded (`u32::MAX`: the last call was not recorded).
static LAST_SEQ: AtomicU32 = AtomicU32::new(u32::MAX);

/// The stream sequence number of the call that just returned, so the call log can point to it.
pub fn last_seq() -> Option<u32> {
    let s = LAST_SEQ.load(Ordering::Relaxed);
    (s != u32::MAX).then_some(s)
}
static STREAM: Mutex<Option<Stream>> = Mutex::new(None);

pub fn open(dir: &Path) -> Result<(), String> {
    open_named(dir, "pmove-v2.bin")
}

/// Ends the current stream (flushed and closed) and continues in a new file. Used at the end of a scenario
/// for the synthetic query calls of wq-random mode (`ffi_wqrandom.rs`), so the live recording stays as it was.
pub fn switch_stream(dir: &Path, name: &str) -> Result<(), String> {
    flush();
    open_named(dir, name)
}

fn open_named(dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(name);
    let file = OpenOptions::new().create(true).write(true).truncate(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = BufWriter::with_capacity(4 << 20, file);
    let mut head = pmq::MAGIC.to_vec();
    let info = format!(
        "format=2\nlayout=i386, measured from the engine headers by crates/csrs-spy/layout/run.sh\nplayermove_t={}\nhead={}\nusercmd_t={}\nmovevars_t={}\nphysinfo={}\nhulls={}\nphysent_t={}\npmtrace_t={}\ntrace_t={}\nhull_data=hull_t[8..40]\ncon_printf=format string only, arguments not recorded\nfiles=COM_LoadFile records the sha256 only, but memfgets results are the lines read: game data, keep recordings private\n",
        pm::SIZE, pm::HEAD, pm::CMD_SIZE, pm::MOVEVARS_SIZE, pm::PHYSINFO_SIZE, pm::HULLS_SIZE, L::PHYSENT_SIZE, L::PMTRACE_SIZE, L::TRACE_T_SIZE
    );
    pmq::chunk(&mut head, kind::STREAM_INFO, info.as_bytes());
    // Which reference build produced this stream (set by the runner: e2e/s05/scenario.sh).
    let label = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty() && !v.contains('\n'));
    let reference = format!(
        "reference={}\ngame_library_sha256={}\nengine_sha256={}\n",
        label("CSRS_SPY_REFERENCE").unwrap_or_else(|| "unlabelled".into()),
        label("CSRS_SPY_GAMELIB_SHA256").unwrap_or_else(|| "unknown".into()),
        label("CSRS_SPY_ENGINE_SHA256").unwrap_or_else(|| "unknown".into())
    );
    pmq::chunk(&mut head, kind::STREAM_INFO, reference.as_bytes());
    w.write_all(&head).map_err(|e| e.to_string())?;
    unsafe { csrs_spy_con_hook = con_record as *const () as usize };
    *STREAM.lock().unwrap() = Some(Stream { w, seq: 0 });
    Ok(())
}

pub fn flush() {
    if let Ok(mut s) = STREAM.lock() {
        if let Some(s) = s.as_mut() {
            let _ = s.w.flush();
        }
    }
}

fn info(text: &str) {
    if let Ok(mut s) = STREAM.lock() {
        if let Some(s) = s.as_mut() {
            let mut b = Vec::new();
            pmq::chunk(&mut b, kind::STREAM_INFO, text.as_bytes());
            let _ = s.w.write_all(&b);
        }
    }
}

/// Looks up game-library globals the movement code keeps between calls (exported symbols only).
pub unsafe fn find_game_state(dlsym_next: impl core::ops::Fn(&CStr) -> *mut c_void) -> String {
    STUCK_LAST = dlsym_next(c"rgStuckLast") as *const u8;
    let found = if STUCK_LAST.is_null() { "not exported" } else { "found" };
    info(&format!("game_state.rgStuckLast={found}, {STUCK_LAST_BYTES} bytes before each call\n"));
    format!("rgStuckLast {found}")
}

/// Records a client command (outside calls): the movement version and similar settings arrive this way.
pub fn client_command(entity: i32, time: f32, line: &[u8]) {
    let mut e = Enc::default();
    e.i32(entity).f32(time).str(Some(line));
    if let Ok(mut s) = STREAM.lock() {
        if let Some(s) = s.as_mut() {
            let mut b = Vec::new();
            pmq::chunk(&mut b, kind::CLIENT_COMMAND, &e.0);
            let _ = s.w.write_all(&b);
        }
    }
}

pub fn mark(time: f32, label: &str) {
    let mut e = Enc::default();
    e.f32(time).str(Some(label.as_bytes()));
    if let Ok(mut s) = STREAM.lock() {
        if let Some(s) = s.as_mut() {
            let mut b = Vec::new();
            pmq::chunk(&mut b, kind::MARK, &e.0);
            let _ = s.w.write_all(&b);
        }
    }
}

// ---- reading engine memory ---------------------------------------------------------------------

unsafe fn rd_i32(p: *const u8, off: usize) -> i32 {
    core::ptr::read_unaligned(p.add(off) as *const i32)
}
unsafe fn rd_ptr(p: *const u8, off: usize) -> usize {
    core::ptr::read_unaligned(p.add(off) as *const usize)
}
unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    core::slice::from_raw_parts(p, n)
}
unsafe fn vec3(p: *const f32) -> [f32; 3] {
    if p.is_null() {
        return [f32::NAN; 3];
    }
    [*p, *p.add(1), *p.add(2)]
}
unsafe fn opt_vec3(p: *const f32) -> Option<[f32; 3]> {
    (!p.is_null()).then(|| vec3(p))
}
unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a [u8]> {
    (!p.is_null()).then(|| CStr::from_ptr(p).to_bytes())
}
unsafe fn usehull() -> i32 {
    if CUR.is_null() { -1 } else { rd_i32(CUR, L::USEHULL) }
}

/// A `physent_t *` as (list, index) inside the current `playermove_t`, or None.
unsafe fn physref_of(pe: *const u8) -> Option<(u8, u32)> {
    if CUR.is_null() || pe.is_null() {
        return None;
    }
    let a = pe as usize;
    for (list, base, max) in [(0u8, L::PHYSENTS, L::MAX_PHYSENTS), (1, L::MOVEENTS, L::MAX_MOVEENTS), (2, L::VISENTS, L::MAX_PHYSENTS)] {
        let start = CUR as usize + base;
        if a >= start && a < start + max * L::PHYSENT_SIZE && (a - start) % L::PHYSENT_SIZE == 0 {
            return Some((list, ((a - start) / L::PHYSENT_SIZE) as u32));
        }
    }
    None
}
unsafe fn physref(e: &mut Enc, pe: *const u8) {
    pmq::enc_physref(e, physref_of(pe), pe as u32);
}
/// A `model_s *`: raw pointer, name, type (the engine's `model_t`, `common/com_model.h`).
unsafe fn modelref(e: &mut Enc, m: *const u8) {
    e.u32(m as u32);
    if m.is_null() {
        e.str(None).i32(-1);
        return;
    }
    let name = bytes(m.add(L::MODEL_NAME), L::MODEL_NAME_LEN);
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    e.str(Some(&name[..end])).i32(rd_i32(m, L::MODEL_TYPE));
}
/// A `hull_s *`: raw pointer, handle (ordinal of the PM_HullForBsp query that returned it, or -1),
/// then u8 present + hull_t[8..40] (first/last clip node, clip mins/maxs).
unsafe fn hullref(e: &mut Enc, h: *const u8, handle: i64) {
    e.u32(h as u32).i32(handle as i32);
    if h.is_null() {
        e.u8(0);
    } else {
        e.u8(1).bytes(bytes(h.add(L::HULL_DATA.start), L::HULL_DATA.len()));
    }
}
fn hull_handle(h: usize) -> i64 {
    CALL.lock().ok().and_then(|c| c.as_ref().and_then(|c| c.hulls.iter().rev().find(|x| x.0 == h).map(|x| i64::from(x.1)))).unwrap_or(-1)
}

// ---- query bookkeeping -------------------------------------------------------------------------

/// Takes the next ordinal and enters one nesting level; None when no call is being recorded.
fn enter() -> Option<(u32, u8, i32)> {
    let uh = unsafe { usehull() };
    let mut g = CALL.lock().ok()?;
    let c = g.as_mut()?;
    let ord = c.next_ordinal;
    c.next_ordinal += 1;
    let depth = c.depth;
    c.depth += 1;
    Some((ord, depth, uh))
}

fn leave(t: Option<(u32, u8, i32)>, f: Fn, args: Enc, result: Enc) {
    let Some((ordinal, depth, usehull)) = t else { return };
    let class = pmq::fn_info(f as u16).map(|x| x.2).unwrap_or(Class::Utility) as u8;
    let q = pmq::Query { ordinal, fn_id: f as u16, depth, class, usehull, args: args.0, result: result.0 };
    if let Ok(mut g) = CALL.lock() {
        if let Some(c) = g.as_mut() {
            c.depth = c.depth.saturating_sub(1);
            c.queries += 1;
            // Studio bone records the engine's answer caused (random-query sessions only; `ffi_blend`).
            for b in crate::ffi_blend::take_pending() {
                pmq::chunk(&mut c.buf, crate::wqr::kind::STUDIO_BONES, &b.encode());
            }
            pmq::chunk(&mut c.buf, kind::QUERY, &q.encode());
        }
    }
}

unsafe fn orig_fn<F: Copy>(f: Fn) -> F {
    core::mem::transmute_copy(&ORIG[f as usize - 1])
}

/// i386 `pmtrace_t` returned by value: a 68-byte aggregate, returned through a hidden pointer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PmTrace([u32; 17]);
const _: () = assert!(core::mem::size_of::<PmTrace>() == L::PMTRACE_SIZE);

fn trace_bytes(t: &PmTrace) -> &[u8] {
    unsafe { bytes(t.0.as_ptr() as *const u8, L::PMTRACE_SIZE) }
}

// ---- the hooks (one per playermove_t callback) -------------------------------------------------

unsafe extern "C" fn q_info_value_for_key(s: *const c_char, key: *const c_char) -> *const c_char {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*const c_char, *const c_char) -> *const c_char>(Fn::InfoValueForKey)(s, key);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.str(cstr(s)).str(cstr(key));
    o.str(cstr(r));
    leave(t, Fn::InfoValueForKey, a, o);
    r
}

unsafe extern "C" fn q_particle(origin: *const f32, color: c_int, life: f32, zpos: c_int, zvel: c_int) {
    let t = enter();
    orig_fn::<unsafe extern "C" fn(*const f32, c_int, f32, c_int, c_int)>(Fn::Particle)(origin, color, life, zpos, zvel);
    let mut a = Enc::default();
    a.opt_vec3(opt_vec3(origin)).i32(color).f32(life).i32(zpos).i32(zvel);
    leave(t, Fn::Particle, a, Enc::default());
}

unsafe extern "C" fn q_test_player_position(pos: *mut f32, ptrace: *mut PmTrace) -> c_int {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut PmTrace) -> c_int>(Fn::TestPlayerPosition)(pos, ptrace);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(pos)).u8(!ptrace.is_null() as u8);
    o.i32(r);
    if !ptrace.is_null() {
        o.bytes(trace_bytes(&*ptrace));
    }
    leave(t, Fn::TestPlayerPosition, a, o);
    r
}

/// Called by the console stubs (build.rs) with the callback id and the format string.
unsafe extern "C" fn con_record(id: u32, fmt: *const c_char) {
    let f = match id {
        4 => Fn::ConNPrintf,
        5 => Fn::ConDPrintf,
        _ => Fn::ConPrintf,
    };
    let t = enter();
    let mut a = Enc::default();
    a.str(cstr(fmt));
    leave(t, f, a, Enc::default());
}

unsafe extern "C" fn q_sys_float_time() -> f64 {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn() -> f64>(Fn::SysFloatTime)();
    let mut o = Enc::default();
    o.f64(r);
    leave(t, Fn::SysFloatTime, Enc::default(), o);
    r
}

unsafe extern "C" fn q_stuck_touch(hitent: c_int, ptrace: *mut PmTrace) {
    let t = enter();
    let mut a = Enc::default();
    a.i32(hitent).u8(!ptrace.is_null() as u8);
    if !ptrace.is_null() {
        a.bytes(trace_bytes(&*ptrace));
    }
    orig_fn::<unsafe extern "C" fn(c_int, *mut PmTrace)>(Fn::StuckTouch)(hitent, ptrace);
    leave(t, Fn::StuckTouch, a, Enc::default());
}

unsafe extern "C" fn q_point_contents(p: *mut f32, truecontents: *mut c_int) -> c_int {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut c_int) -> c_int>(Fn::PointContents)(p, truecontents);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(p)).u8(!truecontents.is_null() as u8);
    o.i32(r);
    if !truecontents.is_null() {
        o.i32(*truecontents);
    }
    leave(t, Fn::PointContents, a, o);
    r
}

unsafe extern "C" fn q_true_point_contents(p: *mut f32) -> c_int {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut f32) -> c_int>(Fn::TruePointContents)(p);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(p));
    o.i32(r);
    leave(t, Fn::TruePointContents, a, o);
    r
}

unsafe extern "C" fn q_hull_point_contents(hull: *mut c_void, num: c_int, p: *mut f32) -> c_int {
    let handle = hull_handle(hull as usize);
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut c_void, c_int, *mut f32) -> c_int>(Fn::HullPointContents)(hull, num, p);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    hullref(&mut a, hull as *const u8, handle);
    a.i32(num).vec3(vec3(p));
    o.i32(r);
    leave(t, Fn::HullPointContents, a, o);
    r
}

unsafe extern "C" fn q_player_trace(start: *mut f32, end: *mut f32, flags: c_int, ignore_pe: c_int) -> PmTrace {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut f32, c_int, c_int) -> PmTrace>(Fn::PlayerTrace)(start, end, flags, ignore_pe);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(start)).vec3(vec3(end)).i32(flags).i32(ignore_pe);
    o.bytes(trace_bytes(&r));
    leave(t, Fn::PlayerTrace, a, o);
    r
}

unsafe extern "C" fn q_trace_line(start: *mut f32, end: *mut f32, flags: c_int, usehull: c_int, ignore_pe: c_int) -> *mut PmTrace {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut f32, c_int, c_int, c_int) -> *mut PmTrace>(Fn::TraceLine)(start, end, flags, usehull, ignore_pe);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(start)).vec3(vec3(end)).i32(flags).i32(usehull).i32(ignore_pe);
    o.u8(!r.is_null() as u8);
    if !r.is_null() {
        o.bytes(trace_bytes(&*r));
    }
    leave(t, Fn::TraceLine, a, o);
    r
}

unsafe extern "C" fn q_random_long(lo: c_int, hi: c_int) -> c_int {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(c_int, c_int) -> c_int>(Fn::RandomLong)(lo, hi);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.i32(lo).i32(hi);
    o.i32(r);
    leave(t, Fn::RandomLong, a, o);
    r
}

unsafe extern "C" fn q_random_float(lo: f32, hi: f32) -> f32 {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(f32, f32) -> f32>(Fn::RandomFloat)(lo, hi);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.f32(lo).f32(hi);
    o.f32(r);
    leave(t, Fn::RandomFloat, a, o);
    r
}

unsafe extern "C" fn q_get_model_type(m: *mut c_void) -> c_int {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut c_void) -> c_int>(Fn::GetModelType)(m);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    modelref(&mut a, m as *const u8);
    o.i32(r);
    leave(t, Fn::GetModelType, a, o);
    r
}

unsafe extern "C" fn q_get_model_bounds(m: *mut c_void, mins: *mut f32, maxs: *mut f32) {
    let t = enter();
    orig_fn::<unsafe extern "C" fn(*mut c_void, *mut f32, *mut f32)>(Fn::GetModelBounds)(m, mins, maxs);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    modelref(&mut a, m as *const u8);
    o.opt_vec3(opt_vec3(mins)).opt_vec3(opt_vec3(maxs));
    leave(t, Fn::GetModelBounds, a, o);
}

unsafe extern "C" fn q_hull_for_bsp(pe: *mut u8, offset: *mut f32) -> *mut c_void {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut u8, *mut f32) -> *mut c_void>(Fn::HullForBsp)(pe, offset);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    physref(&mut a, pe);
    let own = t.map(|x| i64::from(x.0)).unwrap_or(-1);
    hullref(&mut o, r as *const u8, own);
    o.opt_vec3(opt_vec3(offset));
    if let (Some((ord, ..)), false) = (t, r.is_null()) {
        if let Ok(mut g) = CALL.lock() {
            if let Some(c) = g.as_mut() {
                c.hulls.push((r as usize, ord));
            }
        }
    }
    leave(t, Fn::HullForBsp, a, o);
    r
}

unsafe extern "C" fn q_trace_model(pe: *mut u8, start: *mut f32, end: *mut f32, trace: *mut u8) -> f32 {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*mut u8, *mut f32, *mut f32, *mut u8) -> f32>(Fn::TraceModel)(pe, start, end, trace);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    physref(&mut a, pe);
    a.vec3(vec3(start)).vec3(vec3(end)).u8(!trace.is_null() as u8);
    o.f32(r);
    if !trace.is_null() {
        o.bytes(bytes(trace, L::TRACE_T_SIZE));
    }
    leave(t, Fn::TraceModel, a, o);
    r
}

unsafe extern "C" fn q_com_file_size(name: *const c_char) -> c_int {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*const c_char) -> c_int>(Fn::ComFileSize)(name);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.str(cstr(name));
    o.i32(r);
    leave(t, Fn::ComFileSize, a, o);
    r
}

unsafe extern "C" fn q_com_load_file(path: *const c_char, usehunk: c_int, plen: *mut c_int) -> *mut u8 {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(*const c_char, c_int, *mut c_int) -> *mut u8>(Fn::ComLoadFile)(path, usehunk, plen);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.str(cstr(path)).i32(usehunk).u8(!plen.is_null() as u8);
    let len = if plen.is_null() { -1 } else { *plen };
    o.u32(r as u32).i32(len);
    if !r.is_null() && len >= 0 {
        o.u8(1).bytes(&Sha256::digest(bytes(r, len as usize)));
    } else {
        o.u8(0);
    }
    leave(t, Fn::ComLoadFile, a, o);
    r
}

unsafe extern "C" fn q_com_free_file(buf: *mut c_void) {
    let t = enter();
    orig_fn::<unsafe extern "C" fn(*mut c_void)>(Fn::ComFreeFile)(buf);
    let mut a = Enc::default();
    a.u32(buf as u32);
    leave(t, Fn::ComFreeFile, a, Enc::default());
}

unsafe extern "C" fn q_memfgets(mem: *mut u8, size: c_int, pos: *mut c_int, buf: *mut c_char, bufsize: c_int) -> *mut c_char {
    let t = enter();
    let pos_in = if pos.is_null() { -1 } else { *pos };
    let r = orig_fn::<unsafe extern "C" fn(*mut u8, c_int, *mut c_int, *mut c_char, c_int) -> *mut c_char>(Fn::Memfgets)(mem, size, pos, buf, bufsize);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.u32(mem as u32).i32(size).i32(pos_in).i32(bufsize);
    o.u8(!r.is_null() as u8).i32(if pos.is_null() { -1 } else { *pos }).str(cstr(r));
    leave(t, Fn::Memfgets, a, o);
    r
}

unsafe extern "C" fn q_play_sound(channel: c_int, sample: *const c_char, volume: f32, attenuation: f32, flags: c_int, pitch: c_int) {
    let t = enter();
    orig_fn::<unsafe extern "C" fn(c_int, *const c_char, f32, f32, c_int, c_int)>(Fn::PlaySound)(channel, sample, volume, attenuation, flags, pitch);
    let mut a = Enc::default();
    a.i32(channel).str(cstr(sample)).f32(volume).f32(attenuation).i32(flags).i32(pitch);
    leave(t, Fn::PlaySound, a, Enc::default());
}

unsafe extern "C" fn q_trace_texture(ground: c_int, start: *mut f32, end: *mut f32) -> *const c_char {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(c_int, *mut f32, *mut f32) -> *const c_char>(Fn::TraceTexture)(ground, start, end);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.i32(ground).vec3(vec3(start)).vec3(vec3(end));
    o.str(cstr(r));
    leave(t, Fn::TraceTexture, a, o);
    r
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn q_playback_event_full(
    flags: c_int, client: c_int, event: u16, delay: f32, origin: *mut f32, angles: *mut f32,
    f1: f32, f2: f32, i1: c_int, i2: c_int, b1: c_int, b2: c_int,
) {
    let t = enter();
    let mut a = Enc::default();
    a.i32(flags).i32(client).u16(event).f32(delay).opt_vec3(opt_vec3(origin)).opt_vec3(opt_vec3(angles));
    a.f32(f1).f32(f2).i32(i1).i32(i2).i32(b1).i32(b2);
    type F = unsafe extern "C" fn(c_int, c_int, u16, f32, *mut f32, *mut f32, f32, f32, c_int, c_int, c_int, c_int);
    orig_fn::<F>(Fn::PlaybackEventFull)(flags, client, event, delay, origin, angles, f1, f2, i1, i2, b1, b2);
    leave(t, Fn::PlaybackEventFull, a, Enc::default());
}

/// The filter handed to the engine in place of the game's: records the decision, returns it unchanged.
unsafe extern "C" fn q_filter(pe: *mut u8) -> c_int {
    let t = enter();
    let game: unsafe extern "C" fn(*mut u8) -> c_int = core::mem::transmute(CUR_FILTER);
    let r = game(pe);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    physref(&mut a, pe);
    o.i32(r);
    leave(t, Fn::Filter, a, o);
    r
}

/// Swaps in q_filter for the duration of one `*Ex` query; returns (filter to pass, previous filter).
unsafe fn push_filter(filter: usize) -> (usize, usize) {
    let prev = CUR_FILTER;
    if filter == 0 {
        return (0, prev);
    }
    CUR_FILTER = filter;
    (q_filter as *const () as usize, prev)
}

unsafe extern "C" fn q_player_trace_ex(start: *mut f32, end: *mut f32, flags: c_int, filter: usize) -> PmTrace {
    let t = enter();
    let (f, prev) = push_filter(filter);
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut f32, c_int, usize) -> PmTrace>(Fn::PlayerTraceEx)(start, end, flags, f);
    CUR_FILTER = prev;
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(start)).vec3(vec3(end)).i32(flags).u8((filter != 0) as u8);
    o.bytes(trace_bytes(&r));
    leave(t, Fn::PlayerTraceEx, a, o);
    r
}

unsafe extern "C" fn q_test_player_position_ex(pos: *mut f32, ptrace: *mut PmTrace, filter: usize) -> c_int {
    let t = enter();
    let (f, prev) = push_filter(filter);
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut PmTrace, usize) -> c_int>(Fn::TestPlayerPositionEx)(pos, ptrace, f);
    CUR_FILTER = prev;
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(pos)).u8(!ptrace.is_null() as u8).u8((filter != 0) as u8);
    o.i32(r);
    if !ptrace.is_null() {
        o.bytes(trace_bytes(&*ptrace));
    }
    leave(t, Fn::TestPlayerPositionEx, a, o);
    r
}

unsafe extern "C" fn q_trace_line_ex(start: *mut f32, end: *mut f32, flags: c_int, usehull: c_int, filter: usize) -> *mut PmTrace {
    let t = enter();
    let (f, prev) = push_filter(filter);
    let r = orig_fn::<unsafe extern "C" fn(*mut f32, *mut f32, c_int, c_int, usize) -> *mut PmTrace>(Fn::TraceLineEx)(start, end, flags, usehull, f);
    CUR_FILTER = prev;
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.vec3(vec3(start)).vec3(vec3(end)).i32(flags).i32(usehull).u8((filter != 0) as u8);
    o.u8(!r.is_null() as u8);
    if !r.is_null() {
        o.bytes(trace_bytes(&*r));
    }
    leave(t, Fn::TraceLineEx, a, o);
    r
}

unsafe extern "C" fn q_trace_surface(ground: c_int, start: *mut f32, end: *mut f32) -> *mut c_void {
    let t = enter();
    let r = orig_fn::<unsafe extern "C" fn(c_int, *mut f32, *mut f32) -> *mut c_void>(Fn::TraceSurface)(ground, start, end);
    let (mut a, mut o) = (Enc::default(), Enc::default());
    a.i32(ground).vec3(vec3(start)).vec3(vec3(end));
    o.u32(r as u32);
    leave(t, Fn::TraceSurface, a, o);
    r
}

/// Hook address per function id - 1 (ids 4-6 are the console stubs).
fn hooks() -> [usize; CALLBACKS] {
    [
        q_info_value_for_key as *const () as usize,
        q_particle as *const () as usize,
        q_test_player_position as *const () as usize,
        csrs_spy_con_0 as *const () as usize,
        csrs_spy_con_1 as *const () as usize,
        csrs_spy_con_2 as *const () as usize,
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

// ---- around a call -----------------------------------------------------------------------------

unsafe fn entities(buf: &mut Vec<u8>, p: *const u8, list: u8, count_off: usize, base: usize, max: usize) {
    let n = (rd_i32(p, count_off).max(0) as usize).min(max);
    let mut e = Enc::default();
    e.u8(list).u32(n as u32);
    for i in 0..n {
        let pe = p.add(base + i * L::PHYSENT_SIZE);
        e.bytes(bytes(pe, L::PHYSENT_SIZE));
        let m = rd_ptr(pe, L::PHYSENT_MODEL) as *const u8;
        let mut tmp = Enc::default();
        modelref(&mut tmp, m);
        e.bytes(&tmp.0[4..]); // name and type; the raw pointer is already inside the physent bytes
    }
    pmq::chunk(buf, kind::ENTITIES, &e.0);
}

/// Records `call` (the real PM_Init or PM_Move) with all its callbacks. `entry`: 0 PM_Init, 1 PM_Move.
pub unsafe fn record_call(p: *mut u8, entry: u8, server: i32, time: f32, call: impl FnOnce()) {
    LAST_SEQ.store(u32::MAX, Ordering::Relaxed);
    if p.is_null() || !CUR.is_null() {
        return call(); // no struct, or a nested call (not expected): forward only
    }
    let seq = match STREAM.lock() {
        Ok(mut g) => match g.as_mut() {
            Some(s) => {
                s.seq += 1;
                s.seq - 1
            }
            None => return call(),
        },
        Err(_) => return call(),
    };
    LAST_SEQ.store(seq, Ordering::Relaxed);
    let mut buf = Vec::with_capacity(8192);
    let mut e = Enc::default();
    e.u32(seq).u8(entry).i32(server).f32(time).i32(rd_i32(p, pm::H_PLAYER_INDEX));
    pmq::chunk(&mut buf, kind::CALL_BEGIN, &e.0);
    let mut s = Enc::default();
    s.bytes(bytes(p, pm::HEAD)).bytes(bytes(p.add(pm::CMD), pm::CMD_SIZE));
    s.i32(rd_i32(p, pm::NUMMOVEENT)).i32(rd_i32(p, pm::NUMVISENT));
    s.bytes(bytes(p.add(pm::PHYSINFO), pm::PHYSINFO_SIZE));
    let mv = rd_ptr(p, pm::MOVEVARS_PTR) as *const u8;
    if mv.is_null() {
        s.bytes(&[0; pm::MOVEVARS_SIZE]);
    } else {
        s.bytes(bytes(mv, pm::MOVEVARS_SIZE));
    }
    s.bytes(bytes(p.add(pm::PLAYER_MINS), pm::HULLS_SIZE)).i32(rd_i32(p, L::RUNFUNCS));
    pmq::chunk(&mut buf, kind::STATE_BEFORE, &s.0);
    entities(&mut buf, p, 0, pm::HEAD - 4, L::PHYSENTS, L::MAX_PHYSENTS);
    entities(&mut buf, p, 1, pm::NUMMOVEENT, L::MOVEENTS, L::MAX_MOVEENTS);
    entities(&mut buf, p, 2, pm::NUMVISENT, L::VISENTS, L::MAX_PHYSENTS);
    if !STUCK_LAST.is_null() {
        let mut g = Enc::default();
        g.str(Some(b"rgStuckLast")).u32(STUCK_LAST_BYTES as u32).bytes(bytes(STUCK_LAST, STUCK_LAST_BYTES));
        pmq::chunk(&mut buf, kind::GAME_STATE, &g.0);
    }

    // Swap the callbacks in, run the call, swap them back.
    let hook = hooks();
    for i in 0..CALLBACKS {
        let off = pmq::FNS[i].3;
        ORIG[i] = rd_ptr(p, off);
        if ORIG[i] != 0 {
            core::ptr::write_unaligned(p.add(off) as *mut usize, hook[i]);
        }
    }
    csrs_spy_con_orig = [ORIG[3], ORIG[4], ORIG[5]];
    note_fpenv(seq, "before");
    CUR = p;
    *CALL.lock().unwrap() = Some(Call { buf, seq, next_ordinal: 0, queries: 0, depth: 0, hulls: Vec::new() });

    call();

    let c = CALL.lock().unwrap().take();
    CUR = core::ptr::null_mut();
    note_fpenv(seq, "after");
    // Indexing, not `iter`: a reference to a `static mut` is what the index avoids.
    #[allow(clippy::needless_range_loop)]
    for i in 0..CALLBACKS {
        if ORIG[i] != 0 {
            core::ptr::write_unaligned(p.add(pmq::FNS[i].3) as *mut usize, ORIG[i]);
        }
    }
    if entry == 1 {
        crate::ffi_reask::note_live_call(p);
    }
    let Some(mut c) = c else { return };
    let mut a = Enc::default();
    let numtouch = rd_i32(p, pm::NUMTOUCH);
    a.bytes(bytes(p, pm::HEAD)).i32(numtouch);
    let n = (numtouch.max(0) as usize).min(L::MAX_TOUCH);
    a.bytes(bytes(p.add(L::TOUCHINDEX), n * L::PMTRACE_SIZE));
    pmq::chunk(&mut c.buf, kind::STATE_AFTER, &a.0);
    let mut end = Enc::default();
    end.u32(c.seq).u32(c.queries);
    pmq::chunk(&mut c.buf, kind::CALL_END, &end.0);
    if let Ok(mut g) = STREAM.lock() {
        if let Some(s) = g.as_mut() {
            let _ = s.w.write_all(&c.buf);
        }
    }
}
