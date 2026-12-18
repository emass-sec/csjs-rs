// SPDX-License-Identifier: GPL-3.0-or-later
//! `PM_Move` through the game library (S4 task 6c, M2; `docs/game-interface.md` sections 13 and 14, the
//! `player_move` row of the adapter table): ReGameDLL's own movement code runs on the adapter's `playermove_t`, and
//! every callback it makes is a trampoline here into the engine's movement world, the same
//! [`csrs_pmove::World`] the native games use (`csrs_pmove_world::with_world`). So the C movement code and the Rust
//! port of it answer to one collision implementation, and can be compared on it.
//!
//! **The world is lent like the context** (rule 4, [`crate::active`]): [`with_world`] publishes it for exactly the
//! call into C, the trampolines **take** it while they use it, and every exit restores the previous value. The
//! engine context itself is not lent during `PM_Move` (it is borrowed by the world): the movement code's only
//! engine-table call, `UTIL_PlayerByIndex`'s `pfnPEntityOfEntIndex` (`pm_shared.cpp:3523`, `util.cpp:420-431`),
//! reads the edict block alone; any other would be refused and counted.
//!
//! **What C may dereference** (read in ReGameDLL's `pm_shared.cpp`): of everything a callback returns, only the
//! hull of `PM_HullForBsp` (`hull->firstclipnode`, `:2359`) and the strings of `PM_TraceTexture` (`:355`) and
//! `PM_Info_ValueForKey` (`:2755`, its first byte). Those three are real C memory of the adapter's; everything else
//! the movement code gets back (`physent_t::model`) is a token it only compares with null and passes back.
//!
//! **Order of access to the shared struct.** Callbacks get pointers into `playermove_t` itself (`PM_PlayerTrace`
//! of `pmove->origin`, `PM_TraceModel` of a physent). Each trampoline reads its arguments through the raw pointers
//! first, then makes the one `&mut PlayerMove` the world query takes, and writes its out-parameters through the raw
//! pointers only after that borrow has ended.
//!
//! A callback ReGameDLL's movement code never makes (read in its source: `PM_Particle`, `Con_NPrintf`,
//! `PM_TruePointContents`, `PM_TraceLine`, `RandomFloat`, `COM_FileSize`, `PM_PlaybackEventFull` and the three
//! `Ex` forms) stops the process, as an unsupported engine slot does (review M1).

use core::ffi::{c_char, c_int, c_void, CStr};
use core::mem::size_of;
use core::ptr::{self, NonNull};
use std::cell::Cell;

use csrs_abi::pm::{FnConNPrintf, FnConPrintf, Hull, PhysEnt, PlayerMove, PmTrace, Trace, MAX_MOVEENTS, MAX_PHYSENTS};
use csrs_pmove::world::{EntList, EntRef, HullRef};
use csrs_pmove::World;

use crate::adapter;
use crate::engfuncs::guard;
use crate::report;

type Vec3 = [f32; 3];

/// The world type the trampolines see.
type DynWorld = dyn World;

/// Hull slots for `PM_HullForBsp` answers within one `PM_Move` (C's engine returns pointers into its models; here a
/// slot holds the answer's first clip node, and the world's token beside it). Slot 0 is the answer to a query that
/// failed: a valid hull whose token no query accepts, so C never dereferences null.
pub(crate) const HULL_SLOTS: usize = 2 * MAX_PHYSENTS;

/// The adapter's C memory for the movement callbacks' answers.
pub(crate) struct PmMemory {
    pub hulls: [Hull; HULL_SLOTS],
    /// `PM_TraceTexture`'s answer: up to 32 bytes and a NUL.
    pub texture: [u8; 33],
    /// `PM_Info_ValueForKey`'s answer: the first byte of the value and a NUL.
    pub info: [u8; 2],
}

thread_local! {
    /// The published world, its lifetime erased; `None` outside `PM_Move`, and while a trampoline uses it.
    static WORLD: Cell<Option<NonNull<DynWorld>>> = const { Cell::new(None) };
    /// The world tokens of the hull slots, and the next slot (from 1) in this `PM_Move`.
    static HULL_TOKENS: Cell<(usize, [usize; HULL_SLOTS])> = const { Cell::new((1, [0; HULL_SLOTS])) };
    /// The first fault of this `PM_Move` the world did not see (a bad pointer, a callback with no world lent).
    static FAULT: Cell<Option<&'static str>> = const { Cell::new(None) };
}

struct Restore(Option<NonNull<DynWorld>>);

impl Drop for Restore {
    fn drop(&mut self) {
        WORLD.set(self.0);
    }
}

/// Runs `f` (the call into `PM_Move`) with `w` lent to the trampolines; the faults of the call come back with its
/// result.
pub(crate) fn with_world<'a, R>(w: &'a mut (dyn World + 'a), f: impl FnOnce() -> R) -> (R, Option<&'static str>) {
    let p: NonNull<dyn World + 'a> = NonNull::from(w);
    // SAFETY: only the trait object's lifetime bound changes (same layout). The pointer is used only through
    // `try_world` while `f` runs, `f` returns before `w`'s borrow ends, and `Restore` removes it on every exit.
    let p: NonNull<DynWorld> = unsafe { core::mem::transmute::<NonNull<dyn World + 'a>, NonNull<DynWorld>>(p) };
    let _restore = Restore(WORLD.replace(Some(p)));
    HULL_TOKENS.set((1, [0; HULL_SLOTS]));
    FAULT.set(None);
    let r = f();
    (r, FAULT.take())
}

fn fault(what: &'static str) {
    if FAULT.get().is_none() {
        FAULT.set(Some(what));
    }
}

/// The lent world and the shared struct for one query, or `None` (and a fault) when no world is lent.
fn try_world<R>(f: impl FnOnce(&mut DynWorld, &mut PlayerMove) -> R) -> Option<R> {
    let Some(p) = WORLD.take() else {
        fault("a movement callback outside PM_Move");
        return None;
    };
    let _restore = Restore(Some(p));
    let pm = adapter::with(|a| a.pmove.as_ptr())?;
    // SAFETY: the world was published by `with_world` from a `&mut` whose owner is suspended in the call into C that
    // reached this trampoline, and taken out of the cell, so no other `&mut` is made from it until `_restore`. The
    // struct is the adapter's own allocation; the game, suspended in this callback, does not touch it until the
    // callback returns, and the trampolines read their pointer arguments before and write their out-parameters
    // after this borrow (module comment).
    let (w, pm) = unsafe { (&mut *p.as_ptr(), &mut *pm) };
    Some(f(w, pm))
}

/// A `vec3_t` argument, `None` (and a fault) for null.
///
/// # Safety
/// `p` must be null or point at three readable floats.
unsafe fn v3(p: *const f32) -> Option<Vec3> {
    if p.is_null() {
        fault("a null vector");
        return None;
    }
    // SAFETY: by the caller; C's `vec3_t` is 4-byte aligned, read unaligned all the same.
    Some(unsafe { ptr::read_unaligned(p.cast::<Vec3>()) })
}

/// Which list and index a `physent_t` pointer of the shared struct is, by address alone.
fn ent_ref(pe: *const PhysEnt) -> Option<EntRef> {
    let pm = adapter::with(|a| a.pmove.as_ptr())?;
    // SAFETY: places in the adapter's live allocation; no reference is made.
    let lists = unsafe {
        [
            (EntList::Phys, ptr::addr_of!((*pm).physents) as usize, MAX_PHYSENTS),
            (EntList::Move, ptr::addr_of!((*pm).moveents) as usize, MAX_MOVEENTS),
            (EntList::Vis, ptr::addr_of!((*pm).visents) as usize, MAX_PHYSENTS),
        ]
    };
    let a = pe as usize;
    let size = size_of::<PhysEnt>();
    let r = lists.into_iter().find_map(|(list, base, n)| {
        let off = a.checked_sub(base)?;
        (off < n * size && off % size == 0).then_some(EntRef { list, index: off / size })
    });
    if r.is_none() {
        fault("a physent pointer that is not in the shared struct");
    }
    r
}

/// The adapter's answer memory, from its raw allocation.
fn memory() -> Option<*mut PmMemory> {
    adapter::with(|a| a.pm_memory.as_ptr())
}

// ---- the callbacks ReGameDLL's movement code makes ----

/// `PM_Info_ValueForKey(pmove->physinfo, key)`: the movement code reads the first byte only (`pm_shared.cpp:2755`).
unsafe extern "C" fn info_value_for_key(s: *const c_char, key: *const c_char) -> *const c_char {
    guard("pm.PM_Info_ValueForKey", c"".as_ptr(), || {
        let physinfo = adapter::with(|a| a.pmove.as_ptr()).map(|pm| {
            // SAFETY: a place in the adapter's live allocation; no reference is made.
            unsafe { ptr::addr_of!((*pm).physinfo) as *const c_char }
        });
        if key.is_null() || physinfo != Some(s) {
            fault("PM_Info_ValueForKey of another string than pmove->physinfo");
            return c"".as_ptr();
        }
        // SAFETY: a C string from the game.
        let key = unsafe { CStr::from_ptr(key) }.to_owned();
        let b = try_world(|w, pm| w.physinfo_value_first_byte(pm, &key)).unwrap_or(0);
        let Some(m) = memory() else { return c"".as_ptr() };
        // SAFETY: the adapter's answer memory, from its raw allocation; C reads it after this returns.
        unsafe {
            (*m).info = [b, 0];
            ptr::addr_of!((*m).info) as *const c_char
        }
    })
}

unsafe extern "C" fn test_player_position(pos: *mut f32, ptrace: *mut PmTrace) -> c_int {
    guard("pm.PM_TestPlayerPosition", -1, || {
        // SAFETY: the game's vector.
        let Some(pos) = (unsafe { v3(pos) }) else { return -1 };
        let mut t = PmTrace::default();
        let want = !ptrace.is_null();
        let hit = try_world(|w, pm| w.test_player_position(pm, pos, want.then_some(&mut t))).unwrap_or(-1);
        if want {
            // SAFETY: the game's `pmtrace_t`.
            unsafe { ptrace.write_unaligned(t) };
        }
        hit
    })
}

unsafe extern "C" fn sys_float_time() -> f64 {
    guard("pm.Sys_FloatTime", 0.0, || try_world(|w, pm| w.sys_float_time(pm)).unwrap_or(0.0))
}

unsafe extern "C" fn stuck_touch(hitent: c_int, ptraceresult: *mut PmTrace) {
    guard("pm.PM_StuckTouch", (), || {
        if ptraceresult.is_null() {
            fault("PM_StuckTouch without a trace");
            return;
        }
        // SAFETY: the game's `pmtrace_t`, read before the shared struct is borrowed.
        let mut t = unsafe { ptraceresult.read_unaligned() };
        try_world(|w, pm| w.stuck_touch(pm, hitent, &mut t));
        // SAFETY: as above; the engine's `PM_StuckTouch` writes the caller's trace (`pm_trace.c:849-864`).
        unsafe { ptraceresult.write_unaligned(t) };
    })
}

unsafe extern "C" fn point_contents(p: *mut f32, truecontents: *mut c_int) -> c_int {
    guard("pm.PM_PointContents", 0, || {
        // SAFETY: the game's vector.
        let Some(p) = (unsafe { v3(p) }) else { return 0 };
        let mut tc = 0;
        let want = !truecontents.is_null();
        let c = try_world(|w, pm| w.point_contents(pm, p, want.then_some(&mut tc))).unwrap_or(0);
        if want {
            // SAFETY: the game's `int`.
            unsafe { truecontents.write_unaligned(tc) };
        }
        c
    })
}

unsafe extern "C" fn hull_point_contents(hull: *mut Hull, num: c_int, p: *mut f32) -> c_int {
    guard("pm.PM_HullPointContents", 0, || {
        // SAFETY: the game's vector.
        let Some(p) = (unsafe { v3(p) }) else { return 0 };
        let Some(m) = memory() else { return 0 };
        // SAFETY: a place in the adapter's live allocation; no reference is made.
        let base = unsafe { ptr::addr_of!((*m).hulls) } as usize;
        let off = (hull as usize).wrapping_sub(base);
        if off >= HULL_SLOTS * size_of::<Hull>() || off % size_of::<Hull>() != 0 {
            fault("PM_HullPointContents of a hull no PM_HullForBsp gave");
            return 0;
        }
        let slot = off / size_of::<Hull>();
        let token = HULL_TOKENS.get().1[slot];
        // SAFETY: a hull slot of the adapter's memory (checked above).
        let firstclipnode = unsafe { (*hull).firstclipnode };
        let h = HullRef { ptr: ptr::null_mut::<c_void>().wrapping_byte_add(token), firstclipnode };
        try_world(|w, pm| w.hull_point_contents(pm, h, num, p)).unwrap_or(0)
    })
}

unsafe extern "C" fn player_trace(start: *mut f32, end: *mut f32, trace_flags: c_int, ignore_pe: c_int) -> PmTrace {
    guard("pm.PM_PlayerTrace", PmTrace::default(), || {
        // SAFETY: the game's vectors (often `pmove->origin`), read before the shared struct is borrowed.
        let (Some(s), Some(e)) = (unsafe { v3(start) }, unsafe { v3(end) }) else { return PmTrace::default() };
        try_world(|w, pm| w.player_trace(pm, s, e, trace_flags, ignore_pe)).unwrap_or_default()
    })
}

unsafe extern "C" fn random_long(lo: c_int, hi: c_int) -> c_int {
    guard("pm.RandomLong", lo, || try_world(|w, pm| w.random_long(pm, lo, hi)).unwrap_or(lo))
}

unsafe extern "C" fn get_model_type(model: *mut c_void) -> c_int {
    guard("pm.PM_GetModelType", -1, || try_world(|w, pm| w.get_model_type(pm, model)).unwrap_or(-1))
}

unsafe extern "C" fn get_model_bounds(model: *mut c_void, mins: *mut f32, maxs: *mut f32) {
    guard("pm.PM_GetModelBounds", (), || {
        if mins.is_null() || maxs.is_null() {
            fault("PM_GetModelBounds without its vectors");
            return;
        }
        let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
        try_world(|w, pm| w.get_model_bounds(pm, model, &mut lo, &mut hi));
        // SAFETY: the game's two vectors.
        unsafe {
            mins.cast::<Vec3>().write_unaligned(lo);
            maxs.cast::<Vec3>().write_unaligned(hi);
        }
    })
}

unsafe extern "C" fn hull_for_bsp(pe: *mut PhysEnt, offset: *mut f32) -> *mut c_void {
    guard("pm.PM_HullForBsp", ptr::null_mut(), || {
        let Some(m) = memory() else { return ptr::null_mut() };
        // SAFETY: a place in the adapter's live allocation; no reference is made.
        let slots = unsafe { ptr::addr_of_mut!((*m).hulls) }.cast::<Hull>();
        let answer = |slot: usize, token: usize, firstclipnode: c_int| {
            let (next, mut tokens) = HULL_TOKENS.get();
            tokens[slot] = token;
            HULL_TOKENS.set((next, tokens));
            // SAFETY: slot < HULL_SLOTS, in the adapter's hull array.
            unsafe {
                let h = slots.add(slot);
                (*h).firstclipnode = firstclipnode;
                h.cast::<c_void>()
            }
        };
        // SAFETY: the game's vector.
        let (Some(r), Some(mut off)) = (ent_ref(pe), unsafe { v3(offset) }) else { return answer(0, 0, 0) };
        let Some(h) = try_world(|w, pm| w.hull_for_bsp(pm, r, &mut off)) else { return answer(0, 0, 0) };
        // SAFETY: the game's vector (the answer's offset).
        unsafe { offset.cast::<Vec3>().write_unaligned(off) };
        let (next, _) = HULL_TOKENS.get();
        if next >= HULL_SLOTS {
            fault("more PM_HullForBsp answers in one PM_Move than the adapter keeps");
            return answer(0, 0, 0);
        }
        HULL_TOKENS.set((next + 1, HULL_TOKENS.get().1));
        answer(next, h.ptr as usize, h.firstclipnode)
    })
}

unsafe extern "C" fn trace_model(pe: *mut PhysEnt, start: *mut f32, end: *mut f32, trace: *mut Trace) -> f32 {
    guard("pm.PM_TraceModel", 1.0, || {
        // SAFETY: the game's vectors.
        let (Some(r), Some(s), Some(e)) = (ent_ref(pe), unsafe { v3(start) }, unsafe { v3(end) }) else { return 1.0 };
        if trace.is_null() {
            fault("PM_TraceModel without a trace");
            return 1.0;
        }
        // SAFETY: the game's `trace_t`, read before the shared struct is borrowed (the world writes every field).
        let mut t = unsafe { trace.read_unaligned() };
        let f = try_world(|w, pm| w.trace_model(pm, r, s, e, &mut t)).unwrap_or(1.0);
        // SAFETY: as above.
        unsafe { trace.write_unaligned(t) };
        f
    })
}

unsafe extern "C" fn play_sound(channel: c_int, sample: *const c_char, volume: f32, attenuation: f32, flags: c_int, pitch: c_int) {
    guard("pm.PM_PlaySound", (), || {
        if sample.is_null() {
            fault("PM_PlaySound without a sample");
            return;
        }
        // SAFETY: a C string from the game.
        let sample = unsafe { CStr::from_ptr(sample) }.to_owned();
        try_world(|w, pm| w.play_sound(pm, channel, &sample, volume, attenuation, flags, pitch));
    })
}

unsafe extern "C" fn trace_texture(ground: c_int, start: *mut f32, end: *mut f32) -> *const c_char {
    guard("pm.PM_TraceTexture", ptr::null(), || {
        // SAFETY: the game's vectors.
        let (Some(s), Some(e)) = (unsafe { v3(start) }, unsafe { v3(end) }) else { return ptr::null() };
        let Some(name) = try_world(|w, pm| w.trace_texture(pm, ground, s, e)).flatten() else { return ptr::null() };
        let Some(m) = memory() else { return ptr::null() };
        // SAFETY: the adapter's answer memory; C copies the name before the next callback (`pm_shared.cpp:355-363`).
        unsafe {
            let t: &mut [u8; 33] = &mut (*m).texture;
            t[..32].copy_from_slice(&name);
            t[32] = 0;
            t.as_ptr() as *const c_char
        }
    })
}

/// `Con_Printf` / `Con_DPrintf`, C-variadic: as the adapter's other variadic stubs, a cdecl function of the fixed
/// argument, which a variadic call reaches correctly (the caller owns the argument area). The format is logged
/// unformatted; the movement result does not depend on it.
unsafe extern "C" fn con_printf_plain(fmt: *const c_char) {
    console(false, fmt);
}

unsafe extern "C" fn con_dprintf_plain(fmt: *const c_char) {
    console(true, fmt);
}

fn console(developer: bool, fmt: *const c_char) {
    guard(if developer { "pm.Con_DPrintf" } else { "pm.Con_Printf" }, (), || {
        if fmt.is_null() {
            return;
        }
        // SAFETY: a C string from the game.
        let f = unsafe { CStr::from_ptr(fmt) }.to_owned();
        report::trace(&format!("pm.Con_{}Printf: {}", if developer { "D" } else { "" }, f.to_string_lossy().trim_end()));
        try_world(|w, pm| if developer { w.con_dprintf(pm, &f, &[]) } else { w.con_printf(pm, &f, &[]) });
    })
}

// ---- callbacks the movement code never makes: the fail-stop ----

fn stop(name: &str) -> ! {
    eprintln!("csrs-gamedll: the game's movement code called playermove_t::{name}, which the adapter does not implement; stopping");
    std::process::abort()
}

unsafe extern "C" fn particle(_o: *mut f32, _c: c_int, _l: f32, _z: c_int, _v: c_int) {
    stop("PM_Particle")
}
unsafe extern "C" fn con_nprintf_plain(_i: c_int, _fmt: *const c_char) {
    stop("Con_NPrintf")
}
unsafe extern "C" fn true_point_contents(_p: *mut f32) -> c_int {
    stop("PM_TruePointContents")
}
unsafe extern "C" fn trace_line(_s: *mut f32, _e: *mut f32, _f: c_int, _h: c_int, _i: c_int) -> *mut PmTrace {
    stop("PM_TraceLine")
}
unsafe extern "C" fn random_float(_l: f32, _h: f32) -> f32 {
    stop("RandomFloat")
}
unsafe extern "C" fn file_size(_n: *mut c_char) -> c_int {
    stop("COM_FileSize")
}
#[allow(clippy::too_many_arguments)] // the C signature
unsafe extern "C" fn playback_event_full(
    _f: c_int,
    _c: c_int,
    _e: u16,
    _d: f32,
    _o: *mut f32,
    _a: *mut f32,
    _f1: f32,
    _f2: f32,
    _i1: c_int,
    _i2: c_int,
    _b1: c_int,
    _b2: c_int,
) {
    stop("PM_PlaybackEventFull")
}
unsafe extern "C" fn player_trace_ex(_s: *mut f32, _e: *mut f32, _f: c_int, _i: csrs_abi::pm::FnIgnore) -> PmTrace {
    stop("PM_PlayerTraceEx")
}
unsafe extern "C" fn test_player_position_ex(_p: *mut f32, _t: *mut PmTrace, _i: csrs_abi::pm::FnIgnore) -> c_int {
    stop("PM_TestPlayerPositionEx")
}
unsafe extern "C" fn trace_line_ex(_s: *mut f32, _e: *mut f32, _f: c_int, _h: c_int, _i: csrs_abi::pm::FnIgnore) -> *mut PmTrace {
    stop("PM_TraceLineEx")
}

/// Fills every callback of the adapter's `playermove_t` (the file ones are `PM_Init`'s, in [`crate::engfuncs`]).
///
/// # Safety
/// `pm` must be the adapter's own struct, not yet seen by C or not in use by it.
pub(crate) unsafe fn install(pm: *mut PlayerMove) {
    // SAFETY: a cdecl callee of the fixed arguments is called correctly by a variadic call (module comment of
    // `con_printf_plain`); the transmutes change only the declared variadic tail.
    let (printf, dprintf, nprintf) = unsafe {
        (
            core::mem::transmute::<unsafe extern "C" fn(*const c_char), FnConPrintf>(con_printf_plain),
            core::mem::transmute::<unsafe extern "C" fn(*const c_char), FnConPrintf>(con_dprintf_plain),
            core::mem::transmute::<unsafe extern "C" fn(c_int, *const c_char), FnConNPrintf>(con_nprintf_plain),
        )
    };
    // SAFETY: by the caller.
    unsafe {
        (*pm).PM_Info_ValueForKey = Some(info_value_for_key);
        (*pm).PM_Particle = Some(particle);
        (*pm).PM_TestPlayerPosition = Some(test_player_position);
        (*pm).Con_NPrintf = Some(nprintf);
        (*pm).Con_DPrintf = Some(dprintf);
        (*pm).Con_Printf = Some(printf);
        (*pm).Sys_FloatTime = Some(sys_float_time);
        (*pm).PM_StuckTouch = Some(stuck_touch);
        (*pm).PM_PointContents = Some(point_contents);
        (*pm).PM_TruePointContents = Some(true_point_contents);
        (*pm).PM_HullPointContents = Some(hull_point_contents);
        (*pm).PM_PlayerTrace = Some(player_trace);
        (*pm).PM_TraceLine = Some(trace_line);
        (*pm).RandomLong = Some(random_long);
        (*pm).RandomFloat = Some(random_float);
        (*pm).PM_GetModelType = Some(get_model_type);
        (*pm).PM_GetModelBounds = Some(get_model_bounds);
        (*pm).PM_HullForBsp = Some(hull_for_bsp);
        (*pm).PM_TraceModel = Some(trace_model);
        (*pm).COM_FileSize = Some(file_size);
        (*pm).PM_PlaySound = Some(play_sound);
        (*pm).PM_TraceTexture = Some(trace_texture);
        (*pm).PM_PlaybackEventFull = Some(playback_event_full);
        (*pm).PM_PlayerTraceEx = Some(player_trace_ex);
        (*pm).PM_TestPlayerPositionEx = Some(test_player_position_ex);
        (*pm).PM_TraceLineEx = Some(trace_line_ex);
    }
}

/// The trampolines called as ReGameDLL's movement code calls them: through the function pointers of the adapter's
/// `playermove_t`, with raw pointers (often into that struct), while a scripted world is lent. No library is
/// needed, so these run under Miri and check the aliasing of the shared struct. The console callbacks are left to
/// the real-library test: they are reached through a transmuted variadic pointer (module comment), which is outside
/// Rust's abstract machine.
#[cfg(test)]
mod tests {
    use super::*;
    use csrs_abi::pm::PmPlane;

    /// Answers every query from a script and records what the movement code asked.
    #[derive(Default)]
    struct Scripted {
        seen: Vec<String>,
        hull_token: usize,
    }

    impl World for Scripted {
        fn player_trace(&mut self, pm: &mut PlayerMove, start: Vec3, end: Vec3, trace_flags: c_int, ignore_pe: c_int) -> PmTrace {
            self.seen.push(format!("player_trace {start:?} {end:?} {trace_flags} {ignore_pe} origin {:?}", pm.origin));
            PmTrace { fraction: 0.5, endpos: [1.0, 2.0, 3.0], ent: 4, plane: PmPlane { normal: [0.0, 0.0, 1.0], dist: 8.0 }, ..PmTrace::default() }
        }
        fn test_player_position(&mut self, _pm: &mut PlayerMove, pos: Vec3, trace: Option<&mut PmTrace>) -> c_int {
            self.seen.push(format!("test_player_position {pos:?} {}", trace.is_some()));
            if let Some(t) = trace {
                t.ent = 7;
            }
            7
        }
        fn point_contents(&mut self, _pm: &mut PlayerMove, p: Vec3, truecontents: Option<&mut c_int>) -> c_int {
            self.seen.push(format!("point_contents {p:?}"));
            if let Some(t) = truecontents {
                *t = -9;
            }
            -3
        }
        fn hull_point_contents(&mut self, _pm: &mut PlayerMove, hull: HullRef, num: c_int, p: Vec3) -> c_int {
            self.seen.push(format!("hull_point_contents {} {} {num} {p:?}", hull.ptr as usize, hull.firstclipnode));
            -2
        }
        fn hull_for_bsp(&mut self, _pm: &mut PlayerMove, pe: EntRef, offset: &mut Vec3) -> HullRef {
            self.seen.push(format!("hull_for_bsp {:?} {} {offset:?}", pe.list, pe.index));
            *offset = [10.0, 20.0, 30.0];
            HullRef { ptr: ptr::null_mut::<c_void>().wrapping_byte_add(self.hull_token), firstclipnode: 5 }
        }
        fn get_model_type(&mut self, _pm: &mut PlayerMove, model: *mut c_void) -> c_int {
            self.seen.push(format!("get_model_type {}", model as usize));
            1
        }
        fn get_model_bounds(&mut self, _pm: &mut PlayerMove, _model: *mut c_void, mins: &mut Vec3, maxs: &mut Vec3) {
            *mins = [-1.0; 3];
            *maxs = [1.0; 3];
        }
        fn trace_model(&mut self, _pm: &mut PlayerMove, pe: EntRef, start: Vec3, end: Vec3, trace: &mut Trace) -> f32 {
            self.seen.push(format!("trace_model {:?} {} {start:?} {end:?}", pe.list, pe.index));
            trace.fraction = 0.25;
            0.25
        }
        fn stuck_touch(&mut self, pm: &mut PlayerMove, hitent: c_int, trace: &mut PmTrace) {
            // As the engine's: the touch goes into the shared struct, and the caller's trace is written.
            self.seen.push(format!("stuck_touch {hitent} {}", trace.ent));
            pm.touchindex[pm.numtouch as usize] = *trace;
            pm.numtouch += 1;
            trace.hitgroup = 3;
        }
        fn trace_texture(&mut self, _pm: &mut PlayerMove, ground: c_int, _start: Vec3, _end: Vec3) -> Option<[u8; 32]> {
            (ground != 0).then(|| {
                let mut n = [0u8; 32];
                n[..7].copy_from_slice(b"-0METAL");
                n
            })
        }
        fn physinfo_value_first_byte(&mut self, pm: &mut PlayerMove, key: &CStr) -> u8 {
            self.seen.push(format!("physinfo {}", key.to_string_lossy()));
            pm.physinfo[0] as u8
        }
        fn random_long(&mut self, _pm: &mut PlayerMove, lo: c_int, hi: c_int) -> c_int {
            (lo + hi) / 2
        }
        fn sys_float_time(&mut self, _pm: &mut PlayerMove) -> f64 {
            12.5
        }
        fn play_sound(&mut self, _pm: &mut PlayerMove, channel: c_int, sample: &CStr, volume: f32, _a: f32, _f: c_int, pitch: c_int) {
            self.seen.push(format!("play_sound {channel} {} {volume} {pitch}", sample.to_string_lossy()));
        }
        fn con_printf(&mut self, _pm: &mut PlayerMove, _fmt: &CStr, _args: ConArgs) {}
        fn con_dprintf(&mut self, _pm: &mut PlayerMove, _fmt: &CStr, _args: ConArgs) {}
        fn load_file(&mut self, _pm: &mut PlayerMove, _path: &CStr, _usehunk: c_int, _length: &mut c_int) -> *mut u8 {
            ptr::null_mut()
        }
        fn memfgets(&mut self, _pm: &mut PlayerMove, _file: *mut u8, _size: c_int, _pos: &mut c_int, _buf: &mut [u8]) -> bool {
            false
        }
        fn free_file(&mut self, _pm: &mut PlayerMove, _file: *mut u8) {}
    }

    use csrs_pmove::world::ConArgs;

    fn installed() -> (impl Drop, *mut PlayerMove) {
        let heap = crate::heap::CHeap::new(4, 64).unwrap();
        let guard = adapter::test_install(heap, crate::Config::default());
        let pm = adapter::with(|a| a.pmove.as_ptr()).unwrap();
        // SAFETY: the adapter's own struct, not seen by any C code.
        unsafe { install(pm) };
        (guard, pm)
    }

    #[test]
    fn every_callback_reaches_the_lent_world_and_writes_back_as_c_expects() {
        let (_a, pm) = installed();
        let mut w = Scripted { hull_token: 0x40, ..Scripted::default() };
        // SAFETY: as the movement code: the struct through its raw pointer, the callbacks it installed, pointers into
        // the struct as arguments; nothing else touches the struct meanwhile.
        let ((), fault) = with_world(&mut w, || unsafe {
            (*pm).origin = [100.0, 200.0, 300.0];
            (*pm).physinfo[0] = b'1' as c_char;
            let origin = ptr::addr_of_mut!((*pm).origin).cast::<f32>();
            let mut end = [100.0f32, 200.0, 0.0];

            let t = (*pm).PM_PlayerTrace.unwrap()(origin, end.as_mut_ptr(), 0, -1);
            assert_eq!((t.fraction, t.endpos, t.ent, t.plane.dist), (0.5, [1.0, 2.0, 3.0], 4, 8.0));

            let mut tr = PmTrace::default();
            assert_eq!((*pm).PM_TestPlayerPosition.unwrap()(origin, &mut tr), 7);
            assert_eq!(tr.ent, 7);
            assert_eq!((*pm).PM_TestPlayerPosition.unwrap()(origin, ptr::null_mut()), 7);

            let mut tc = 0;
            assert_eq!((*pm).PM_PointContents.unwrap()(origin, &mut tc), -3);
            assert_eq!(tc, -9);

            // A hull answer is C memory the movement code reads, and its token comes back with the next query.
            let mut off = [0.0f32; 3];
            let pe = ptr::addr_of_mut!((*pm).physents[2]);
            let h = (*pm).PM_HullForBsp.unwrap()(pe, off.as_mut_ptr()).cast::<Hull>();
            assert!(!h.is_null());
            assert_eq!(((*h).firstclipnode, off), (5, [10.0, 20.0, 30.0]));
            assert_eq!((*pm).PM_HullPointContents.unwrap()(h, (*h).firstclipnode, origin), -2);
            // A physent pointer outside the struct: the failure hull (slot 0), never null.
            let mut alien = core::mem::zeroed::<PhysEnt>();
            let h0 = (*pm).PM_HullForBsp.unwrap()(&mut alien, off.as_mut_ptr()).cast::<Hull>();
            assert!(!h0.is_null() && h0 != h);

            let mut t = Trace::default();
            let me = ptr::addr_of_mut!((*pm).moveents[1]);
            assert_eq!((*pm).PM_TraceModel.unwrap()(me, origin, end.as_mut_ptr(), &mut t), 0.25);
            assert_eq!(t.fraction, 0.25);

            // The world appends to the shared struct while C holds a pointer to the trace it passed.
            let mut st = PmTrace { ent: 6, ..PmTrace::default() };
            (*pm).PM_StuckTouch.unwrap()(6, &mut st);
            assert_eq!(((*pm).numtouch, (*pm).touchindex[0].ent, st.hitgroup), (1, 6, 3));

            let name = (*pm).PM_TraceTexture.unwrap()(1, origin, end.as_mut_ptr());
            assert_eq!(CStr::from_ptr(name).to_bytes(), b"-0METAL");
            assert!((*pm).PM_TraceTexture.unwrap()(0, origin, end.as_mut_ptr()).is_null());

            let physinfo = ptr::addr_of!((*pm).physinfo).cast::<c_char>();
            let v = (*pm).PM_Info_ValueForKey.unwrap()(physinfo, c"slj".as_ptr());
            assert_eq!(CStr::from_ptr(v).to_bytes(), b"1");

            assert_eq!((*pm).RandomLong.unwrap()(0, 10), 5);
            assert_eq!((*pm).Sys_FloatTime.unwrap()(), 12.5);
            assert_eq!((*pm).PM_GetModelType.unwrap()(ptr::null_mut::<c_void>().wrapping_byte_add(0x80)), 1);
            let (mut lo, mut hi) = ([0.0f32; 3], [0.0f32; 3]);
            (*pm).PM_GetModelBounds.unwrap()(ptr::null_mut(), lo.as_mut_ptr(), hi.as_mut_ptr());
            assert_eq!((lo, hi), ([-1.0; 3], [1.0; 3]));
            (*pm).PM_PlaySound.unwrap()(4, c"player/pl_step1.wav".as_ptr(), 0.5, 0.8, 0, 100);
        });
        assert_eq!(fault, Some("a physent pointer that is not in the shared struct"), "only the alien physent faults");
        assert_eq!(
            w.seen,
            [
                "player_trace [100.0, 200.0, 300.0] [100.0, 200.0, 0.0] 0 -1 origin [100.0, 200.0, 300.0]",
                "test_player_position [100.0, 200.0, 300.0] true",
                "test_player_position [100.0, 200.0, 300.0] false",
                "point_contents [100.0, 200.0, 300.0]",
                "hull_for_bsp Phys 2 [0.0, 0.0, 0.0]",
                "hull_point_contents 64 5 5 [100.0, 200.0, 300.0]",
                "trace_model Move 1 [100.0, 200.0, 300.0] [100.0, 200.0, 0.0]",
                "stuck_touch 6 6",
                "physinfo slj",
                "get_model_type 128",
                "play_sound 4 player/pl_step1.wav 0.5 100",
            ]
        );
    }

    #[test]
    fn outside_pm_move_a_callback_answers_its_default_and_faults() {
        let (_a, pm) = installed();
        let mut p = [0.0f32; 3];
        // SAFETY: the installed callbacks, with a vector of the caller's.
        let (c, f) = unsafe { ((*pm).PM_PointContents.unwrap()(p.as_mut_ptr(), ptr::null_mut()), (*pm).RandomLong.unwrap()(3, 9)) };
        assert_eq!((c, f), (0, 3), "no world lent: the defaults");
        let mut w = Scripted::default();
        // The fault of a call without a world is kept until the next PM_Move reports it; a lent world starts clean.
        let ((), fault) = with_world(&mut w, || ());
        assert_eq!(fault, None);
        assert!(WORLD.get().is_none(), "the world is withdrawn after the call");
    }
}
