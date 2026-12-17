// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: the engine-call log (S4 task 2b, format in `calllog.rs` and `docs/calllog-format.md`).
//! Active only when `CSRS_SPY_CALLLOG=1`; otherwise nothing here is installed and the spy behaves as before.
//!
//! - **Game -> engine.** Typed hooks for the `enginefuncs_t` slots S4's milestones need (the census's slots
//!   and the plain world queries): arguments, results, output parameters and the entity state a call changes.
//!   Index conversions are only counted (the census's counting trampolines). `pfnIsCareerMatch` is summarized by
//!   result. Every other slot gets a logging trampoline (`build.rs`) that writes its name in call order without
//!   arguments, so an unexpected call is still seen where it happened.
//! - **Engine -> game.** Every `DLL_FUNCTIONS` and `NEW_DLL_FUNCTIONS` entry is wrapped, so the frame structure,
//!   the map-load sequence and calls nested inside engine calls (`ShouldCollide` inside a trace,
//!   `OnFreeEntPrivateData` inside `RemoveEntity`) are in order.
//! - **The spy's own actions** (the director's fake players) appear as `spy.*` calls, so the calls they cause are
//!   not mistaken for the engine's.
//!
//! Nothing here changes a value passed between the engine and the game: every hook forwards its arguments and
//! returns the callee's result unchanged. Engine calls made to describe an argument (`pfnIndexOfEdict`) use the
//! engine's function directly, so the census still counts only the game's calls.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

use core::ffi::{c_char, c_int, c_long, c_uint, c_ushort, c_void, CStr};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::BufWriter;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use csrs_abi::names::{DLL_FUNCS, ENGINE_FUNCS};
use csrs_abi::types::{Cvar, Edict, GlobalVars, KeyValueData, StringT, TraceResult};
use sha2::{Digest, Sha256};

use crate::calllog::{Log, J};
use crate::ffi::{count, orig};
use crate::record::json_str;

extern "C" {
    static csrs_spy_tramps: [usize; ENGINE_SLOTS];
    static csrs_spy_ltramps: [usize; ENGINE_SLOTS];
    static mut csrs_spy_untyped_hook: usize;
    static mut csrs_spy_alert_hook: usize;
    fn csrs_spy_alert();
    fn vsnprintf(buf: *mut c_char, n: usize, fmt: *const c_char, ap: *mut c_void) -> c_int;
}

const ENGINE_SLOTS: usize = 159;
const DLL_SLOTS: usize = 50;
const NEW_SLOTS: usize = 5;
const NEW_FUNCS: [&str; NEW_SLOTS] = ["OnFreeEntPrivateData", "GameShutdown", "ShouldCollide", "CvarValue", "CvarValue2"];

const E_INDEX_OF_EDICT: usize = 71;
const E_ALERT_MESSAGE: usize = 61;
/// Index conversions: counted by the census, never logged.
const COUNTED: [usize; 7] = [68, 69, 70, 71, 72, 73, 158];
/// `pfnWrite*`: counted; their values are in the `MessageEnd` line (and in `messages.jsonl`).
const MESSAGE_WRITES: [usize; 8] = [48, 49, 50, 51, 52, 53, 54, 55];
/// Logged by the spy's existing hooks (`ffi.rs`, `ffi_director.rs`).
const TYPED_ELSEWHERE: [usize; 6] = [46, 47, 75, 82, 83, 84];
const IS_CAREER_MATCH: usize = 148;
const D_START_FRAME: usize = 25;
const D_SERVER_DEACTIVATE: usize = 22;
/// `entity_state_t`, `usercmd_t` sizes on i386 (asserted in `csrs-abi/src/layout.rs`).
const ENTITY_STATE_SIZE: usize = 340;
const USERCMD_SIZE: usize = 52;

static ON: AtomicBool = AtomicBool::new(false);

struct State {
    log: Log<BufWriter<File>>,
    frame: u64,
    /// `pfnLoadFileForMe` buffers still loaded: address -> file name, so `pfnFreeFile` names the file.
    files: HashMap<usize, Vec<u8>>,
    dir: std::path::PathBuf,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// What the engine's tables hold for the wrapped game functions: the hook or the real function.
static mut INNER_DLL: [usize; DLL_SLOTS] = [0; DLL_SLOTS];
static mut INNER_NEW: [usize; NEW_SLOTS] = [0; NEW_SLOTS];

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn with(f: impl FnOnce(&mut State)) {
    if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            f(s);
        }
    }
}

fn now() -> f32 {
    crate::ffi::now()
}

fn eng_name(slot: usize) -> String {
    format!("eng.{}", ENGINE_FUNCS[slot].trim_start_matches("pfn"))
}

fn dll_name(slot: usize) -> String {
    format!("dll.{}", DLL_FUNCS[slot].trim_start_matches("pfn"))
}

fn new_name(slot: usize) -> String {
    format!("new.{}", NEW_FUNCS[slot])
}

pub(crate) fn enter(name: &str, args: &J) {
    let t = now();
    with(|s| s.log.enter(name, args, Some(t)));
}

pub(crate) fn exit(ret: &J) {
    with(|s| s.log.exit(ret));
}

pub(crate) fn leaf(name: &str, args: &J, ret: &J) {
    let t = now();
    with(|s| s.log.leaf(name, args, ret, Some(t)));
}

/// Runs `f` as a `spy.<what>` call: the director's own action, with the calls it causes nested inside.
pub(crate) fn spy_call<R>(what: &str, args: impl FnOnce(&mut J), f: impl FnOnce() -> R) -> R {
    if !on() {
        return f();
    }
    let mut j = J::default();
    args(&mut j);
    enter(&format!("spy.{what}"), &j);
    let r = f();
    exit(&J::default());
    r
}

/// A scenario mark (segment label), as in the movement stream.
pub(crate) fn mark(t: f32, label: &str) {
    if on() {
        with(|s| s.log.event("mark", J::default().f("t", t).s("label", Some(label.as_bytes()))));
    }
}

/// A frame starts: called by the spy's `StartFrame` hook before the game's `StartFrame`.
pub(crate) fn frame(t: f32, frametime: f32) {
    if on() {
        with(|s| {
            let n = s.frame;
            s.frame += 1;
            s.log.event("frame", J::default().i("n", n).f("t", t).f("ft", frametime));
        });
    }
}

pub(crate) fn flush() {
    with(|s| {
        s.log.flush();
        let _ = std::fs::write(s.dir.join("calllog-summary.tsv"), s.log.summary_tsv());
    });
}

/// Opens `calllog.jsonl` when `CSRS_SPY_CALLLOG` is set (to anything but `0`).
pub fn open(dir: &Path) -> Result<bool, String> {
    if !std::env::var("CSRS_SPY_CALLLOG").is_ok_and(|v| !v.is_empty() && v != "0") {
        return Ok(false);
    }
    let path = dir.join(crate::calllog::FILE);
    let file = OpenOptions::new().create(true).write(true).truncate(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut log = Log::new(BufWriter::with_capacity(4 << 20, file));
    let label = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "unknown".into());
    let names = |slots: &mut dyn Iterator<Item = usize>| {
        let v: Vec<String> = slots.map(|i| json_str(eng_name(i).as_bytes())).collect();
        format!("[{}]", v.join(","))
    };
    let typed: Vec<usize> = (0..ENGINE_SLOTS).filter(|&i| class(i) == Class::Typed).collect();
    let untyped: Vec<usize> = (0..ENGINE_SLOTS).filter(|&i| class(i) == Class::Untyped).collect();
    let mut info = J::default();
    info.s("reference", Some(label("CSRS_SPY_REFERENCE").as_bytes()))
        .s("game_library_sha256", Some(label("CSRS_SPY_GAMELIB_SHA256").as_bytes()))
        .s("engine_sha256", Some(label("CSRS_SPY_ENGINE_SHA256").as_bytes()))
        .s("layout", Some(b"i386"))
        .s("entity", Some(b"index.serial:classname (serial = edict_t.serialnumber, bumped when the edict is freed)"))
        .raw("typed", &names(&mut typed.into_iter()))
        .raw("counted", &names(&mut COUNTED.into_iter()))
        .raw("message_writes", &names(&mut MESSAGE_WRITES.into_iter()))
        .raw("summarized", &names(&mut [IS_CAREER_MATCH].into_iter()))
        .raw("untyped", &names(&mut untyped.into_iter()))
        .s("dll", Some(b"all 50 DLL_FUNCTIONS and 5 NEW_DLL_FUNCTIONS, typed"));
    log.header(&info);
    *STATE.lock().unwrap() = Some(State { log, frame: 0, files: HashMap::new(), dir: dir.to_path_buf() });
    unsafe {
        csrs_spy_untyped_hook = untyped_hook as *const () as usize;
        csrs_spy_alert_hook = alert_hook as *const () as usize;
    }
    ON.store(true, Ordering::Relaxed);
    Ok(true)
}

#[derive(PartialEq, Clone, Copy)]
enum Class {
    Typed,
    Counted,
    MessageWrite,
    Summarized,
    Untyped,
}

fn class(slot: usize) -> Class {
    if COUNTED.contains(&slot) {
        Class::Counted
    } else if MESSAGE_WRITES.contains(&slot) {
        Class::MessageWrite
    } else if slot == IS_CAREER_MATCH {
        Class::Summarized
    } else if TYPED_ELSEWHERE.contains(&slot) || slot == E_ALERT_MESSAGE || typed_hook(slot).is_some() {
        Class::Typed
    } else {
        Class::Untyped
    }
}

/// Installs the hooks into the table handed to the game library. Slots the spy already hooks keep their hook.
pub unsafe fn install(table: *mut usize) {
    if !on() {
        return;
    }
    for slot in 0..ENGINE_SLOTS {
        let cur = *table.add(slot);
        if cur != csrs_spy_tramps[slot] {
            continue; // hooked elsewhere (messages, user messages, Cmd_*)
        }
        let f = match class(slot) {
            Class::Counted | Class::MessageWrite => continue,
            Class::Summarized => e_is_career_match as *const () as usize,
            Class::Typed if slot == E_ALERT_MESSAGE => csrs_spy_alert as *const () as usize,
            Class::Typed => match typed_hook(slot) {
                Some(f) => f,
                None => continue,
            },
            Class::Untyped => csrs_spy_ltramps[slot],
        };
        *table.add(slot) = f;
    }
}

/// Wraps the engine's `DLL_FUNCTIONS` (after the spy's own hooks are in). `StartFrame` is logged by the
/// spy's `StartFrame` hook itself, so the director's work after it is not nested inside.
pub unsafe fn wrap_dll(table: *mut usize) {
    if !on() {
        return;
    }
    let wrappers = dll_wrappers();
    for (slot, w) in wrappers.iter().enumerate() {
        let cur = *table.add(slot);
        if cur == 0 || slot == D_START_FRAME {
            continue;
        }
        INNER_DLL[slot] = cur;
        *table.add(slot) = *w;
    }
}

pub unsafe fn wrap_new(table: *mut usize) {
    if !on() {
        return;
    }
    let wrappers = [n_on_free as *const () as usize, n_game_shutdown as *const () as usize, n_should_collide as *const () as usize, n_cvar_value as *const () as usize, n_cvar_value2 as *const () as usize];
    for (slot, w) in wrappers.iter().enumerate() {
        let cur = *table.add(slot);
        if cur == 0 {
            continue;
        }
        INNER_NEW[slot] = cur;
        *table.add(slot) = *w;
    }
}

/// `StartFrame`, logged around the game's call only (the spy's hook calls this).
pub(crate) fn start_frame(real: impl FnOnce()) {
    if !on() {
        return real();
    }
    enter(&dll_name(D_START_FRAME), &J::default());
    real();
    exit(&J::default());
}

// ---- argument description -------------------------------------------------------------------------------

unsafe fn globals<'a>() -> Option<&'a GlobalVars> {
    let g = crate::ffi::globals_ptr() as *const GlobalVars;
    g.as_ref()
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a [u8]> {
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_bytes())
    }
}

unsafe fn sz<'a>(s: StringT) -> &'a [u8] {
    match globals() {
        Some(g) if !g.pStringBase.is_null() => CStr::from_ptr(g.pStringBase.offset(s as isize)).to_bytes(),
        _ => b"",
    }
}

unsafe fn v3(p: *const f32) -> Option<[f32; 3]> {
    if p.is_null() {
        None
    } else {
        Some(core::ptr::read_unaligned(p as *const [f32; 3]))
    }
}

/// The engine's index of an edict (`pfnIndexOfEdict`), for callers outside this module (`ffi_blend`).
pub(crate) unsafe fn index_of(e: *const Edict) -> c_int {
    orig::<unsafe extern "C" fn(*const Edict) -> c_int>(E_INDEX_OF_EDICT)(e)
}

/// `"index.serial:classname"` (JSON string), `"index.serial!free"` for a free edict, `null` for none.
unsafe fn eref(e: *const Edict) -> String {
    if e.is_null() {
        return "null".into();
    }
    let index = orig::<unsafe extern "C" fn(*const Edict) -> c_int>(E_INDEX_OF_EDICT)(e);
    let ed = &*e;
    let mut s = format!("{index}.{}", ed.serialnumber);
    if ed.free != 0 {
        s.push_str("!free");
    } else {
        let cls = sz(ed.v.classname);
        if !cls.is_empty() {
            s.push(':');
            s.push_str(&String::from_utf8_lossy(cls));
        }
    }
    json_str(s.as_bytes())
}

/// The entity fields a spawn or a placement sets.
unsafe fn ent_state(e: *const Edict) -> String {
    let Some(ed) = e.as_ref() else { return "null".into() };
    let v = &ed.v;
    let mut o = J::default();
    o.s("model", Some(sz(v.model)))
        .i("mi", v.modelindex)
        .v3("org", Some(v.origin))
        .v3("ang", Some(v.angles))
        .v3("mins", Some(v.mins))
        .v3("maxs", Some(v.maxs))
        .v3("absmin", Some(v.absmin))
        .v3("absmax", Some(v.absmax))
        .i("solid", v.solid)
        .i("mt", v.movetype)
        .i("flags", v.flags)
        .i("eff", v.effects)
        .f("nt", v.nextthink)
        .i("sf", v.spawnflags);
    if v.targetname != 0 {
        o.s("tn", Some(sz(v.targetname)));
    }
    if v.target != 0 {
        o.s("tg", Some(sz(v.target)));
    }
    o.obj()
}

/// S4-R R8: a player's view and animation state (the fields the respawn trace compares), at the think and command
/// calls and when its client's frame is built.
unsafe fn anim_state(e: *const Edict) -> String {
    let Some(ed) = e.as_ref() else { return "null".into() };
    let v = &ed.v;
    let mut o = J::default();
    o.v3("org", Some(v.origin))
        .v3("ang", Some(v.angles))
        .v3("vang", Some(v.v_angle))
        .i("fix", v.fixangle)
        .i("seq", v.sequence)
        .i("gait", v.gaitsequence)
        .f("frame", v.frame)
        .i("bl0", v.blending[0])
        .f("hp", v.health)
        .i("dead", v.deadflag);
    o.obj()
}

unsafe fn trace(j: &mut J, t: *const TraceResult) {
    let Some(t) = t.as_ref() else {
        j.raw("tr", "null");
        return;
    };
    let mut o = J::default();
    o.i("as", t.fAllSolid)
        .i("ss", t.fStartSolid)
        .i("io", t.fInOpen)
        .i("iw", t.fInWater)
        .f("fr", t.flFraction)
        .v3("end", Some(t.vecEndPos))
        .f("pd", t.flPlaneDist)
        .v3("pn", Some(t.vecPlaneNormal))
        .raw("hit", &eref(t.pHit))
        .i("hg", t.iHitgroup);
    j.raw("tr", &o.obj());
}

unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    core::slice::from_raw_parts(p, n)
}

// ---- game -> engine: typed hooks --------------------------------------------------------------------------

type E = *mut Edict;
type CE = *const Edict;
type S = *const c_char;
type V = *const f32;

/// One typed `enginefuncs_t` hook: counts, forwards, and logs `args` before and `ret` after the engine's function.
macro_rules! eng_hook {
    ($name:ident, $slot:expr, ($($a:ident: $t:ty),*) $(-> $r:ty)?, |$j:ident| $args:block, |$rj:ident, $rv:ident| $ret:block) => {
        #[allow(unused_mut, unused_variables, clippy::unused_unit, clippy::let_unit_value)]
        unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? {
            count($slot);
            let f: unsafe extern "C" fn($($t),*) $(-> $r)? = orig($slot);
            if !on() {
                return f($($a),*);
            }
            let mut $j = J::default();
            $args
            enter(&eng_name($slot), &$j);
            let $rv = f($($a),*);
            let mut $rj = J::default();
            $ret
            exit(&$rj);
            $rv
        }
    };
}

eng_hook!(e_precache_model, 0, (name: S) -> c_int, |j| { j.s("name", cstr(name)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_precache_sound, 1, (name: S) -> c_int, |j| { j.s("name", cstr(name)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_set_model, 2, (e: E, m: S), |j| { j.raw("e", &eref(e)).s("m", cstr(m)); }, |r, rv| {
    if let Some(ed) = e.as_ref() {
        r.i("mi", ed.v.modelindex).v3("mins", Some(ed.v.mins)).v3("maxs", Some(ed.v.maxs)).v3("absmin", Some(ed.v.absmin)).v3("absmax", Some(ed.v.absmax));
    }
});
eng_hook!(e_model_index, 3, (m: S) -> c_int, |j| { j.s("m", cstr(m)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_model_frames, 4, (mi: c_int) -> c_int, |j| { j.i("mi", mi); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_set_size, 5, (e: E, mins: V, maxs: V), |j| { j.raw("e", &eref(e)).v3("mins", v3(mins)).v3("maxs", v3(maxs)); }, |r, rv| {
    if let Some(ed) = e.as_ref() {
        r.v3("size", Some(ed.v.size)).v3("absmin", Some(ed.v.absmin)).v3("absmax", Some(ed.v.absmax));
    }
});
eng_hook!(e_vec_to_yaw, 9, (v: V) -> f32, |j| { j.v3("v", v3(v)); }, |r, rv| { r.f("r", rv); });
eng_hook!(e_vec_to_angles, 10, (v: V, out: *mut f32), |j| { j.v3("v", v3(v)); }, |r, rv| { r.v3("out", v3(out)); });
eng_hook!(e_find_by_string, 14, (start: E, field: S, value: S) -> E, |j| { j.raw("start", &eref(start)).s("field", cstr(field)).s("value", cstr(value)); }, |r, rv| { r.raw("r", &eref(rv)); });
eng_hook!(e_find_in_sphere, 16, (start: E, org: V, rad: f32) -> E, |j| { j.raw("start", &eref(start)).v3("org", v3(org)).f("rad", rad); }, |r, rv| { r.raw("r", &eref(rv)); });
eng_hook!(e_find_client_in_pvs, 17, (e: E) -> E, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.raw("r", &eref(rv)); });
eng_hook!(e_make_vectors, 19, (ang: V), |j| { j.v3("ang", v3(ang)); }, |r, rv| {
    if let Some(g) = globals() {
        r.v3("f", Some(g.v_forward)).v3("r", Some(g.v_right)).v3("u", Some(g.v_up));
    }
});
eng_hook!(e_angle_vectors, 20, (ang: V, fw: *mut f32, rt: *mut f32, up: *mut f32), |j| { j.v3("ang", v3(ang)); }, |r, rv| {
    r.v3("f", v3(fw)).v3("r", v3(rt)).v3("u", v3(up));
});
eng_hook!(e_create_entity, 21, () -> E, |j| {}, |r, rv| { r.raw("r", &eref(rv)); });
eng_hook!(e_remove_entity, 22, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
eng_hook!(e_create_named, 23, (cls: c_int) -> E, |j| { j.s("cls", Some(sz(cls))); }, |r, rv| { r.raw("r", &eref(rv)); });
eng_hook!(e_drop_to_floor, 26, (e: E) -> c_int, |j| { j.raw("e", &eref(e)); }, |r, rv| {
    r.i("r", rv);
    if let Some(ed) = e.as_ref() {
        r.v3("org", Some(ed.v.origin)).i("flags", ed.v.flags).raw("ground", &eref(ed.v.groundentity));
    }
});
eng_hook!(e_set_origin, 28, (e: E, org: V), |j| { j.raw("e", &eref(e)).v3("org", v3(org)); }, |r, rv| {
    if let Some(ed) = e.as_ref() {
        r.v3("absmin", Some(ed.v.absmin)).v3("absmax", Some(ed.v.absmax));
    }
});
eng_hook!(e_emit_sound, 29, (e: E, ch: c_int, sample: S, vol: f32, attn: f32, flags: c_int, pitch: c_int), |j| {
    j.raw("e", &eref(e)).i("ch", ch).s("sample", cstr(sample)).f("vol", vol).f("attn", attn).i("flags", flags).i("pitch", pitch);
}, |r, rv| {});
eng_hook!(e_emit_ambient_sound, 30, (e: E, pos: V, sample: S, vol: f32, attn: f32, flags: c_int, pitch: c_int), |j| {
    j.raw("e", &eref(e)).v3("pos", v3(pos)).s("sample", cstr(sample)).f("vol", vol).f("attn", attn).i("flags", flags).i("pitch", pitch);
}, |r, rv| {});
eng_hook!(e_trace_line, 31, (v1: V, v2: V, nm: c_int, skip: E, tr: *mut TraceResult), |j| {
    j.v3("s", v3(v1)).v3("e", v3(v2)).i("nm", nm).raw("skip", &eref(skip));
}, |r, rv| { trace(&mut r, tr); });
eng_hook!(e_trace_toss, 32, (e: E, ignore: E, tr: *mut TraceResult), |j| { j.raw("e", &eref(e)).raw("ignore", &eref(ignore)); }, |r, rv| { trace(&mut r, tr); });
eng_hook!(e_trace_monster_hull, 33, (e: E, v1: V, v2: V, nm: c_int, skip: E, tr: *mut TraceResult) -> c_int, |j| {
    j.raw("ent", &eref(e)).v3("s", v3(v1)).v3("e", v3(v2)).i("nm", nm).raw("skip", &eref(skip));
}, |r, rv| { r.i("r", rv); trace(&mut r, tr); });
eng_hook!(e_trace_hull, 34, (v1: V, v2: V, nm: c_int, hull: c_int, skip: E, tr: *mut TraceResult), |j| {
    j.v3("s", v3(v1)).v3("e", v3(v2)).i("nm", nm).i("hull", hull).raw("skip", &eref(skip));
}, |r, rv| { trace(&mut r, tr); });
eng_hook!(e_trace_model, 35, (v1: V, v2: V, hull: c_int, e: E, tr: *mut TraceResult), |j| {
    j.v3("s", v3(v1)).v3("e", v3(v2)).i("hull", hull).raw("ent", &eref(e));
}, |r, rv| { trace(&mut r, tr); });
eng_hook!(e_trace_texture, 36, (e: E, v1: V, v2: V) -> S, |j| { j.raw("ent", &eref(e)).v3("s", v3(v1)).v3("e", v3(v2)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_server_command, 39, (s: S), |j| { j.s("s", cstr(s)); }, |r, rv| {});
eng_hook!(e_server_execute, 40, (), |j| {}, |r, rv| {});
eng_hook!(e_light_style, 43, (style: c_int, val: S), |j| { j.i("style", style).s("val", cstr(val)); }, |r, rv| {});
eng_hook!(e_decal_index, 44, (name: S) -> c_int, |j| { j.s("name", cstr(name)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_point_contents, 45, (v: V) -> c_int, |j| { j.v3("p", v3(v)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_cvar_register, 56, (cv: *mut Cvar), |j| {
    if let Some(c) = cv.as_ref() {
        j.s("name", cstr(c.name)).s("string", cstr(c.string)).i("flags", c.flags);
    }
}, |r, rv| {
    if let Some(c) = cv.as_ref() {
        r.f("value", c.value);
    }
});
eng_hook!(e_cvar_get_float, 57, (name: S) -> f32, |j| { j.s("name", cstr(name)); }, |r, rv| { r.f("r", rv); });
eng_hook!(e_cvar_get_string, 58, (name: S) -> S, |j| { j.s("name", cstr(name)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_cvar_set_float, 59, (name: S, v: f32), |j| { j.s("name", cstr(name)).f("v", v); }, |r, rv| {});
eng_hook!(e_cvar_set_string, 60, (name: S, v: S), |j| { j.s("name", cstr(name)).s("v", cstr(v)); }, |r, rv| {});
eng_hook!(e_alloc_private, 63, (e: E, size: c_long) -> *mut c_void, |j| { j.raw("e", &eref(e)).i("size", size); }, |r, rv| { r.i("ok", u8::from(!rv.is_null())); });
eng_hook!(e_ent_private, 64, (e: E) -> *mut c_void, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.i("ok", u8::from(!rv.is_null())); });
eng_hook!(e_free_private, 65, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
eng_hook!(e_sz_from_index, 66, (i: c_int) -> S, |j| {}, |r, rv| { r.s("r", cstr(rv)); });
// The returned string_t is an address difference in this process: only the content is recorded.
eng_hook!(e_alloc_string, 67, (s: S) -> c_int, |j| { j.s("s", cstr(s)); }, |r, rv| {});
eng_hook!(e_get_model_ptr, 74, (e: E) -> *mut c_void, |j| {
    j.raw("e", &eref(e));
    if let Some(ed) = e.as_ref() {
        j.i("mi", ed.v.modelindex).s("model", Some(sz(ed.v.model)));
    }
}, |r, rv| { r.i("ok", u8::from(!rv.is_null())); });
eng_hook!(e_server_print, 81, (s: S), |j| { j.s("s", cstr(s)); }, |r, rv| {});
eng_hook!(e_random_long, 90, (lo: c_int, hi: c_int) -> c_int, |j| { j.i("lo", lo).i("hi", hi); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_random_float, 91, (lo: f32, hi: f32) -> f32, |j| { j.f("lo", lo).f("hi", hi); }, |r, rv| { r.f("r", rv); });
eng_hook!(e_set_view, 92, (c: CE, v: CE), |j| { j.raw("client", &eref(c)).raw("view", &eref(v)); }, |r, rv| {});
eng_hook!(e_time, 93, () -> f32, |j| {}, |r, rv| { r.f("r", rv); });
// S4-R R2: the count of entities in use, which the game compares with `maxEntities` before a map-placed weapon respawns.
eng_hook!(e_number_of_entities, 105, () -> c_int, |j| {}, |r, rv| { r.i("r", rv); });
eng_hook!(e_load_file, 95, (name: S, len: *mut c_int) -> *mut u8, |j| { j.s("name", cstr(name)); }, |r, rv| {
    if rv.is_null() {
        r.raw("r", "null");
    } else {
        let n = if len.is_null() { 0 } else { (*len).max(0) as usize };
        r.i("len", n).hex("sha256", &Sha256::digest(bytes(rv, n)));
        let nm = cstr(name).unwrap_or_default().to_vec();
        with(|s| {
            s.files.insert(rv as usize, nm);
        });
    }
});
eng_hook!(e_free_file, 96, (p: *mut c_void), |j| {
    let mut nm = None;
    with(|s| nm = s.files.remove(&(p as usize)));
    j.s("name", nm.as_deref());
}, |r, rv| {});
eng_hook!(e_get_game_dir, 99, (buf: *mut c_char), |j| {}, |r, rv| { r.s("out", cstr(buf)); });
eng_hook!(e_set_client_maxspeed, 102, (e: CE, v: f32), |j| { j.raw("e", &eref(e)).f("v", v); }, |r, rv| {});
eng_hook!(e_get_info_key_buffer, 106, (e: E) -> *mut c_char, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_info_key_value, 107, (buf: S, key: S) -> S, |j| { j.s("buf", cstr(buf)).s("key", cstr(key)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_set_key_value, 108, (buf: *mut c_char, key: *mut c_char, val: *mut c_char), |j| {
    j.s("buf", cstr(buf)).s("key", cstr(key)).s("val", cstr(val));
}, |r, rv| { r.s("buf", cstr(buf)); });
eng_hook!(e_set_client_key_value, 109, (client: c_int, buf: *mut c_char, key: *mut c_char, val: *mut c_char), |j| {
    j.i("client", client).s("buf", cstr(buf)).s("key", cstr(key)).s("val", cstr(val));
}, |r, rv| { r.s("buf", cstr(buf)); });
eng_hook!(e_precache_generic, 112, (name: S) -> c_int, |j| { j.s("name", cstr(name)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_get_player_userid, 113, (e: E) -> c_int, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_is_dedicated, 115, () -> c_int, |j| {}, |r, rv| { r.i("r", rv); });
eng_hook!(e_cvar_get_pointer, 116, (name: S) -> *mut Cvar, |j| { j.s("name", cstr(name)); }, |r, rv| {
    match rv.as_ref() {
        Some(c) => {
            r.s("string", cstr(c.string)).i("flags", c.flags).f("value", c.value);
        }
        None => {
            r.raw("r", "null");
        }
    }
});
eng_hook!(e_get_physics_kv, 119, (e: CE, key: S) -> S, |j| { j.raw("e", &eref(e)).s("key", cstr(key)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_set_physics_kv, 120, (e: CE, key: S, val: S), |j| { j.raw("e", &eref(e)).s("key", cstr(key)).s("val", cstr(val)); }, |r, rv| {});
eng_hook!(e_get_physics_info, 121, (e: CE) -> S, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_precache_event, 122, (ty: c_int, name: S) -> c_ushort, |j| { j.i("type", ty).s("name", cstr(name)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_playback_event, 123, (flags: c_int, inv: CE, idx: c_ushort, delay: f32, org: *mut f32, ang: *mut f32, f1: f32, f2: f32, i1: c_int, i2: c_int, b1: c_int, b2: c_int), |j| {
    j.i("flags", flags).raw("invoker", &eref(inv)).i("event", idx).f("delay", delay).v3("org", v3(org)).v3("ang", v3(ang))
        .f("f1", f1).f("f2", f2).i("i1", i1).i("i2", i2).i("b1", b1).i("b2", b2);
}, |r, rv| {});
eng_hook!(e_set_fat_pvs, 124, (org: V) -> *mut u8, |j| { j.v3("org", v3(org)); }, |r, rv| {});
eng_hook!(e_set_fat_pas, 125, (org: V) -> *mut u8, |j| { j.v3("org", v3(org)); }, |r, rv| {});
eng_hook!(e_check_visibility, 126, (e: CE, pset: *mut u8) -> c_int, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_delta_add_encoder, 129, (name: *mut c_char, f: Option<unsafe extern "C" fn()>), |j| { j.s("name", cstr(name)); }, |r, rv| {});
eng_hook!(e_can_skip_player, 131, (e: CE) -> c_int, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_force_unmodified, 138, (ty: c_int, mins: *mut f32, maxs: *mut f32, name: S), |j| {
    j.i("type", ty).v3("mins", v3(mins)).v3("maxs", v3(maxs)).s("name", cstr(name));
}, |r, rv| {});
eng_hook!(e_add_server_command, 140, (name: S, f: Option<unsafe extern "C" fn()>), |j| { j.s("name", cstr(name)); }, |r, rv| {});
eng_hook!(e_voice_get, 141, (rx: c_int, tx: c_int) -> c_int, |j| { j.i("rx", rx).i("tx", tx); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_voice_set, 142, (rx: c_int, tx: c_int, listen: c_int) -> c_int, |j| { j.i("rx", rx).i("tx", tx).i("listen", listen); }, |r, rv| { r.i("r", rv); });
eng_hook!(e_get_auth_id, 143, (e: E) -> S, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.s("r", cstr(rv)); });
eng_hook!(e_check_parm, 157, (name: *mut c_char, next: *mut *mut c_char) -> c_int, |j| { j.s("name", cstr(name)); }, |r, rv| {
    r.i("r", rv);
    if !next.is_null() && !(*next).is_null() {
        r.s("next", cstr(*next));
    }
});

/// `pfnIsCareerMatch`: about 70,000 calls a session, one answer. Counted by result, no line per call.
unsafe extern "C" fn e_is_career_match() -> c_int {
    count(IS_CAREER_MATCH);
    let r = orig::<unsafe extern "C" fn() -> c_int>(IS_CAREER_MATCH)();
    with(|s| s.log.summarize(&eng_name(IS_CAREER_MATCH), r.to_string()));
    r
}

fn typed_hook(slot: usize) -> Option<usize> {
    let f: *const () = match slot {
        0 => e_precache_model as _,
        1 => e_precache_sound as _,
        2 => e_set_model as _,
        3 => e_model_index as _,
        4 => e_model_frames as _,
        5 => e_set_size as _,
        9 => e_vec_to_yaw as _,
        10 => e_vec_to_angles as _,
        14 => e_find_by_string as _,
        16 => e_find_in_sphere as _,
        17 => e_find_client_in_pvs as _,
        19 => e_make_vectors as _,
        20 => e_angle_vectors as _,
        21 => e_create_entity as _,
        22 => e_remove_entity as _,
        23 => e_create_named as _,
        26 => e_drop_to_floor as _,
        28 => e_set_origin as _,
        29 => e_emit_sound as _,
        30 => e_emit_ambient_sound as _,
        31 => e_trace_line as _,
        32 => e_trace_toss as _,
        33 => e_trace_monster_hull as _,
        34 => e_trace_hull as _,
        35 => e_trace_model as _,
        36 => e_trace_texture as _,
        39 => e_server_command as _,
        40 => e_server_execute as _,
        43 => e_light_style as _,
        44 => e_decal_index as _,
        45 => e_point_contents as _,
        56 => e_cvar_register as _,
        57 => e_cvar_get_float as _,
        58 => e_cvar_get_string as _,
        59 => e_cvar_set_float as _,
        60 => e_cvar_set_string as _,
        63 => e_alloc_private as _,
        64 => e_ent_private as _,
        65 => e_free_private as _,
        66 => e_sz_from_index as _,
        67 => e_alloc_string as _,
        74 => e_get_model_ptr as _,
        81 => e_server_print as _,
        90 => e_random_long as _,
        91 => e_random_float as _,
        92 => e_set_view as _,
        93 => e_time as _,
        95 => e_load_file as _,
        96 => e_free_file as _,
        99 => e_get_game_dir as _,
        102 => e_set_client_maxspeed as _,
        105 => e_number_of_entities as _,
        106 => e_get_info_key_buffer as _,
        107 => e_info_key_value as _,
        108 => e_set_key_value as _,
        109 => e_set_client_key_value as _,
        112 => e_precache_generic as _,
        113 => e_get_player_userid as _,
        115 => e_is_dedicated as _,
        116 => e_cvar_get_pointer as _,
        119 => e_get_physics_kv as _,
        120 => e_set_physics_kv as _,
        121 => e_get_physics_info as _,
        122 => e_precache_event as _,
        123 => e_playback_event as _,
        124 => e_set_fat_pvs as _,
        125 => e_set_fat_pas as _,
        126 => e_check_visibility as _,
        129 => e_delta_add_encoder as _,
        131 => e_can_skip_player as _,
        138 => e_force_unmodified as _,
        140 => e_add_server_command as _,
        141 => e_voice_get as _,
        142 => e_voice_set as _,
        143 => e_get_auth_id as _,
        157 => e_check_parm as _,
        _ => return None,
    };
    Some(f as usize)
}

/// Untyped slots (logging trampolines, `build.rs`): the name in call order, before the engine runs it.
/// The trampoline jumps to the engine afterwards, so calls the engine makes from there follow at the same depth.
unsafe extern "C" fn untyped_hook(slot: u32) {
    let t = now();
    with(|s| {
        let mut j = J::default();
        j.raw("untyped", "1");
        s.log.leaf(&eng_name(slot as usize), &j, &J::default(), Some(t));
    });
}

/// `pfnAlertMessage` (variadic; assembly stub in `build.rs`): the formatted text, before the engine prints it.
unsafe extern "C" fn alert_hook(atype: c_int, fmt: *const c_char, ap: *mut c_void) {
    let mut buf = [0 as c_char; 1024];
    if !fmt.is_null() {
        vsnprintf(buf.as_mut_ptr(), buf.len(), fmt, ap);
    }
    let mut j = J::default();
    j.i("type", atype).s("text", cstr(buf.as_ptr()));
    leaf(&eng_name(E_ALERT_MESSAGE), &j, &J::default());
}

/// `pfnMessageBegin`, `pfnMessageEnd`, `pfnRegUserMsg` and `Cmd_*` are hooked in `ffi.rs` and
/// `ffi_director.rs`; they log through these.
pub(crate) fn message_begin(dest: c_int, msg_type: c_int, name: &str, origin: Option<[f32; 3]>, target: c_int) {
    if on() {
        let mut j = J::default();
        j.i("dest", dest).i("type", msg_type).s("name", Some(name.as_bytes())).v3("org", origin).i("target", target);
        leaf(&eng_name(46), &j, &J::default());
    }
}

pub(crate) fn message_end(name: &str, args_json: &str) {
    if on() {
        let mut j = J::default();
        j.s("name", Some(name.as_bytes())).raw("args", args_json);
        leaf(&eng_name(47), &j, &J::default());
    }
}

pub(crate) fn reg_user_msg(name: &[u8], size: c_int, id: c_int) {
    if on() {
        let mut j = J::default();
        j.s("name", Some(name)).i("size", size);
        let mut r = J::default();
        r.i("r", id);
        leaf(&eng_name(75), &j, &r);
    }
}

pub(crate) unsafe fn cmd(slot: usize, arg: Option<c_int>, r_str: *const c_char, r_int: Option<c_int>) {
    if on() {
        let mut j = J::default();
        if let Some(i) = arg {
            j.i("i", i);
        }
        let mut r = J::default();
        match r_int {
            Some(n) => r.i("r", n),
            None => r.s("r", cstr(r_str)),
        };
        leaf(&eng_name(slot), &j, &r);
    }
}

// ---- engine -> game: DLL_FUNCTIONS and NEW_DLL_FUNCTIONS --------------------------------------------------

/// One wrapped game-library function: logs `args`, calls what the engine's table held, logs `ret`.
macro_rules! game_hook {
    ($name:ident, $inner:ident, $slot:expr, $label:ident, ($($a:ident: $t:ty),*) $(-> $r:ty)?, |$j:ident| $args:block, |$rj:ident, $rv:ident| $ret:block) => {
        #[allow(unused_mut, unused_variables, clippy::unused_unit, clippy::let_unit_value)]
        unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? {
            let f: unsafe extern "C" fn($($t),*) $(-> $r)? = core::mem::transmute($inner[$slot]);
            if !on() {
                return f($($a),*);
            }
            let mut $j = J::default();
            $args
            enter(&$label($slot), &$j);
            let $rv = f($($a),*);
            let mut $rj = J::default();
            $ret
            exit(&$rj);
            $rv
        }
    };
}

macro_rules! dll {
    ($name:ident, $slot:expr, $($rest:tt)*) => { game_hook!($name, INNER_DLL, $slot, dll_name, $($rest)*); };
}
macro_rules! new {
    ($name:ident, $slot:expr, $($rest:tt)*) => { game_hook!($name, INNER_NEW, $slot, new_name, $($rest)*); };
}

dll!(d_game_init, 0, (), |j| {}, |r, rv| {});
dll!(d_spawn, 1, (e: E) -> c_int, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.i("r", rv).raw("st", &ent_state(e)); });
dll!(d_think, 2, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_use, 3, (e: E, o: E), |j| { j.raw("e", &eref(e)).raw("o", &eref(o)); }, |r, rv| {});
dll!(d_touch, 4, (e: E, o: E), |j| { j.raw("e", &eref(e)).raw("o", &eref(o)); }, |r, rv| {});
dll!(d_blocked, 5, (e: E, o: E), |j| { j.raw("e", &eref(e)).raw("o", &eref(o)); }, |r, rv| {});
dll!(d_key_value, 6, (e: E, kvd: *mut KeyValueData), |j| {
    j.raw("e", &eref(e));
    if let Some(k) = kvd.as_ref() {
        j.s("cls", cstr(k.szClassName)).s("key", cstr(k.szKeyName)).s("val", cstr(k.szValue));
    }
}, |r, rv| {
    if let Some(k) = kvd.as_ref() {
        r.i("handled", k.fHandled);
    }
});
dll!(d_save, 7, (e: E, sd: *mut c_void), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_restore, 8, (e: E, sd: *mut c_void, global: c_int) -> c_int, |j| { j.raw("e", &eref(e)).i("global", global); }, |r, rv| { r.i("r", rv); });
// The engine calls SetAbsBox whenever it relinks an entity, so its origin and velocity here trace the entity
// physics (a falling weapon, a moving door) frame by frame.
dll!(d_set_abs_box, 9, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {
    if let Some(ed) = e.as_ref() {
        r.v3("absmin", Some(ed.v.absmin)).v3("absmax", Some(ed.v.absmax)).v3("org", Some(ed.v.origin)).v3("vel", Some(ed.v.velocity));
    }
});
dll!(d_save_write_fields, 10, (sd: *mut c_void, name: S, base: *mut c_void, fields: *mut c_void, n: c_int), |j| { j.s("name", cstr(name)).i("n", n); }, |r, rv| {});
dll!(d_save_read_fields, 11, (sd: *mut c_void, name: S, base: *mut c_void, fields: *mut c_void, n: c_int), |j| { j.s("name", cstr(name)).i("n", n); }, |r, rv| {});
dll!(d_save_global_state, 12, (sd: *mut c_void), |j| {}, |r, rv| {});
dll!(d_restore_global_state, 13, (sd: *mut c_void), |j| {}, |r, rv| {});
dll!(d_reset_global_state, 14, (), |j| {}, |r, rv| {});
dll!(d_client_connect, 15, (e: E, name: S, addr: S, reject: *mut c_char) -> c_int, |j| {
    j.raw("e", &eref(e)).s("name", cstr(name)).s("addr", cstr(addr));
}, |r, rv| {
    r.i("r", rv);
    if rv == 0 {
        r.s("reject", cstr(reject));
    }
});
dll!(d_client_disconnect, 16, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_client_kill, 17, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_client_put_in_server, 18, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| { r.raw("st", &ent_state(e)); });
dll!(d_client_command, 19, (e: E), |j| {
    // Read without counting or logging: the game's own Cmd_* calls follow inside.
    let mut line = cstr(crate::ffi_director::argv_uncounted(0)).unwrap_or_default().to_vec();
    let rest = cstr(crate::ffi_director::args_uncounted()).unwrap_or_default();
    if !rest.is_empty() {
        line.push(b' ');
        line.extend_from_slice(rest);
    }
    j.raw("e", &eref(e)).s("line", Some(&line));
}, |r, rv| {});
dll!(d_client_user_info_changed, 20, (e: E, info: *mut c_char), |j| { j.raw("e", &eref(e)).s("info", cstr(info)); }, |r, rv| {});
dll!(d_server_activate, 21, (edicts: E, count: c_int, maxclients: c_int), |j| {
    j.i("count", count).i("maxclients", maxclients);
    if let Some(g) = globals() {
        j.s("map", Some(sz(g.mapname)));
    }
}, |r, rv| {});
/// `ServerDeactivate` and `GameShutdown` end a session: the census and the log are written after their exit line.
unsafe extern "C" fn d_server_deactivate() {
    let f: unsafe extern "C" fn() = core::mem::transmute(INNER_DLL[D_SERVER_DEACTIVATE]);
    if !on() {
        return f();
    }
    enter(&dll_name(D_SERVER_DEACTIVATE), &J::default());
    f();
    exit(&J::default());
    end_of_session();
}
dll!(d_player_pre_think, 23, (e: E), |j| { j.raw("e", &eref(e)).raw("an", &anim_state(e)); }, |r, rv| {});
dll!(d_player_post_think, 24, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| { r.raw("an", &anim_state(e)); });
dll!(d_parms_new_level, 26, (), |j| {}, |r, rv| {});
dll!(d_parms_change_level, 27, (), |j| {}, |r, rv| {});
dll!(d_get_game_description, 28, () -> S, |j| {}, |r, rv| { r.s("r", cstr(rv)); });
dll!(d_player_customization, 29, (e: E, c: *mut c_void), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_spectator_connect, 30, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_spectator_disconnect, 31, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_spectator_think, 32, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_sys_error, 33, (s: S), |j| { j.s("s", cstr(s)); }, |r, rv| {});
dll!(d_pm_move, 34, (pm: *mut u8, server: c_int), |j| {
    j.i("server", server);
    if !pm.is_null() {
        j.i("player", core::ptr::read_unaligned(pm.add(crate::record::pm::H_PLAYER_INDEX) as *const i32));
    }
}, |r, rv| {
    if let Some(seq) = crate::ffi_pm::last_seq() {
        r.i("v2_seq", seq);
    }
});
dll!(d_pm_init, 35, (pm: *mut u8), |j| {}, |r, rv| {
    if let Some(seq) = crate::ffi_pm::last_seq() {
        r.i("v2_seq", seq);
    }
});
dll!(d_pm_find_texture_type, 36, (name: *mut c_char) -> c_char, |j| { j.s("name", cstr(name)); }, |r, rv| { r.i("r", rv as u8); });
dll!(d_setup_visibility, 37, (view: E, client: E, pvs: *mut *mut u8, pas: *mut *mut u8), |j| { j.raw("view", &eref(view)).raw("client", &eref(client)); }, |r, rv| {});
dll!(d_update_client_data, 38, (e: CE, sw: c_int, cd: *mut u8), |j| { j.raw("e", &eref(e)).i("sendweapons", sw).raw("an", &anim_state(e)); }, |r, rv| {});
dll!(d_add_to_full_pack, 39, (st: *mut u8, index: c_int, ent: E, host: E, hostflags: c_int, player: c_int, pset: *mut u8) -> c_int, |j| {
    j.i("index", index).raw("ent", &eref(ent)).raw("host", &eref(host)).i("hostflags", hostflags).i("player", player);
}, |r, rv| { r.i("r", rv); });
dll!(d_create_baseline, 40, (player: c_int, index: c_int, base: *mut u8, ent: E, pmi: c_int, pmins: *mut f32, pmaxs: *mut f32), |j| {
    j.i("player", player).i("index", index).raw("ent", &eref(ent)).i("pmi", pmi).v3("pmins", v3(pmins)).v3("pmaxs", v3(pmaxs));
}, |r, rv| {
    if !base.is_null() {
        r.hex("baseline", bytes(base, ENTITY_STATE_SIZE));
    }
});
dll!(d_register_encoders, 41, (), |j| {}, |r, rv| {});
dll!(d_get_weapon_data, 42, (e: E, wd: *mut u8) -> c_int, |j| { j.raw("e", &eref(e)); }, |r, rv| { r.i("r", rv); });
dll!(d_cmd_start, 43, (e: CE, cmd: *const u8, seed: c_uint), |j| {
    j.raw("e", &eref(e)).i("seed", seed).raw("an", &anim_state(e));
    if !cmd.is_null() {
        j.hex("cmd", bytes(cmd, USERCMD_SIZE));
    }
}, |r, rv| {});
dll!(d_cmd_end, 44, (e: CE), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
dll!(d_connectionless_packet, 45, (from: *const c_void, args: S, resp: *mut c_char, len: *mut c_int) -> c_int, |j| { j.s("args", cstr(args)); }, |r, rv| { r.i("r", rv); });
dll!(d_get_hull_bounds, 46, (hull: c_int, mins: *mut f32, maxs: *mut f32) -> c_int, |j| { j.i("hull", hull); }, |r, rv| {
    r.i("r", rv).v3("mins", v3(mins)).v3("maxs", v3(maxs));
});
dll!(d_create_instanced_baselines, 47, (), |j| {}, |r, rv| {});
dll!(d_inconsistent_file, 48, (e: CE, name: S, msg: *mut c_char) -> c_int, |j| { j.raw("e", &eref(e)).s("name", cstr(name)); }, |r, rv| { r.i("r", rv); });
dll!(d_allow_lag_compensation, 49, () -> c_int, |j| {}, |r, rv| { r.i("r", rv); });

new!(n_on_free, 0, (e: E), |j| { j.raw("e", &eref(e)); }, |r, rv| {});
unsafe extern "C" fn n_game_shutdown() {
    let f: unsafe extern "C" fn() = core::mem::transmute(INNER_NEW[1]);
    if !on() {
        return f();
    }
    enter(&new_name(1), &J::default());
    f();
    exit(&J::default());
    end_of_session();
}

/// The census and the log, written together, so both cover the same calls.
fn end_of_session() {
    crate::ffi::flush_all();
    flush();
}
new!(n_should_collide, 2, (e: E, o: E) -> c_int, |j| { j.raw("e", &eref(e)).raw("o", &eref(o)); }, |r, rv| { r.i("r", rv); });
new!(n_cvar_value, 3, (e: CE, value: S), |j| { j.raw("e", &eref(e)).s("value", cstr(value)); }, |r, rv| {});
new!(n_cvar_value2, 4, (e: CE, id: c_int, name: S, value: S), |j| { j.raw("e", &eref(e)).i("id", id).s("name", cstr(name)).s("value", cstr(value)); }, |r, rv| {});

fn dll_wrappers() -> [usize; DLL_SLOTS] {
    let f: [*const (); DLL_SLOTS] = [
        d_game_init as _,
        d_spawn as _,
        d_think as _,
        d_use as _,
        d_touch as _,
        d_blocked as _,
        d_key_value as _,
        d_save as _,
        d_restore as _,
        d_set_abs_box as _,
        d_save_write_fields as _,
        d_save_read_fields as _,
        d_save_global_state as _,
        d_restore_global_state as _,
        d_reset_global_state as _,
        d_client_connect as _,
        d_client_disconnect as _,
        d_client_kill as _,
        d_client_put_in_server as _,
        d_client_command as _,
        d_client_user_info_changed as _,
        d_server_activate as _,
        d_server_deactivate as _,
        d_player_pre_think as _,
        d_player_post_think as _,
        core::ptr::null(), // StartFrame: logged by the spy's own hook
        d_parms_new_level as _,
        d_parms_change_level as _,
        d_get_game_description as _,
        d_player_customization as _,
        d_spectator_connect as _,
        d_spectator_disconnect as _,
        d_spectator_think as _,
        d_sys_error as _,
        d_pm_move as _,
        d_pm_init as _,
        d_pm_find_texture_type as _,
        d_setup_visibility as _,
        d_update_client_data as _,
        d_add_to_full_pack as _,
        d_create_baseline as _,
        d_register_encoders as _,
        d_get_weapon_data as _,
        d_cmd_start as _,
        d_cmd_end as _,
        d_connectionless_packet as _,
        d_get_hull_bounds as _,
        d_create_instanced_baselines as _,
        d_inconsistent_file as _,
        d_allow_lag_compensation as _,
    ];
    f.map(|p| p as usize)
}
