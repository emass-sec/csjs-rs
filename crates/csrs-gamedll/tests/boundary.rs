// SPDX-License-Identifier: GPL-3.0-or-later
//! The adapter's C boundary without the real library: a stand-in written in Rust with C's shapes (exported
//! `extern "C"` functions, a copy of the engine table pointer, `MAKE_STRING` of its own static data, `pStringBase`
//! arithmetic, writes through edict pointers), driven by the real engine on the testkit map. Runs natively and under
//! Miri, with Stacked Borrows and with Tree Borrows (`experiments/miri/run.sh`), which checks the pointer rules of
//! `docs/game-interface.md` section 20.3 on every path the stand-in takes:
//!
//! - class functions that allocate private data through the table while the context is lent;
//! - `Spawn` creating, moving and removing entities: `SetAbsBox` and `OnFreeEntPrivateData` run nested inside
//!   engine services, with the context lent on (section 20.2);
//! - nested callbacks re-entering the engine (review H2): `SetAbsBox` allocating a string, and moving another entity
//!   (its `SetAbsBox` nested again); `OnFreeEntPrivateData` allocating a string, sending a message and removing a
//!   second entity (its `OnFreeEntPrivateData` nested again);
//! - a panic in a nested trampoline: contained, the adapter poisoned, every later call refused, the panic re-raised
//!   in Rust once C returned (review M2);
//! - strings the game made from its own memory, resolved by the engine;
//! - cvars, user messages, info buffers, the map's deactivation freeing every private block through the game.
//!
//! The stand-in never calls the three C-variadic slots: a Rust caller would make the non-variadic stubs behind
//! them a signature mismatch. Only C calls them.

use core::cell::Cell;
use core::ffi::{c_char, c_int, c_long, CStr};
use core::ptr;
use std::rc::Rc;

use csrs_abi::tables::{DllFunctions, EngineFuncs, NewDllFunctions};
use csrs_abi::types::{Cvar, Edict, EntVars, GlobalVars, KeyValueData};
use csrs_engine::{Engine, Settings};
use csrs_game::{EntityStore, Record, StringStore};
use csrs_gamedll::{report, CEdictStore, CGame, ClassFn, Config, GameLibrary, LoadError};

/// Marks on `spawnflags` that select a chained callback.
const CHAIN_ON_FREE: c_int = 512;
const CHAIN_ABS_BOX: c_int = 1024;

// ---- the stand-in's "globals" (per thread: tests run in parallel, one adapter per thread) ----

thread_local! {
    static ENG: Cell<*const EngineFuncs> = const { Cell::new(ptr::null()) };
    static GLOBALS: Cell<*mut GlobalVars> = const { Cell::new(ptr::null_mut()) };
    static FREED: Cell<u32> = const { Cell::new(0) };
    static FREED_WITH_DATA: Cell<u32> = const { Cell::new(0) };
    static ACTIVATED: Cell<(c_int, c_int)> = const { Cell::new((0, 0)) };
    static FRAMES: Cell<u32> = const { Cell::new(0) };
    static TEST_CVAR: Cell<*mut Cvar> = const { Cell::new(ptr::null_mut()) };
    static TEST_MSG: Cell<c_int> = const { Cell::new(0) };
    static KEPT: Cell<*mut Edict> = const { Cell::new(ptr::null_mut()) };
    static RODATA: Cell<*mut [u8; 40]> = const { Cell::new(ptr::null_mut()) };
    /// The second entity a chained `OnFreeEntPrivateData` removes, and the one a chained `SetAbsBox` moves.
    static PARTNER: Cell<*mut Edict> = const { Cell::new(ptr::null_mut()) };
    static MOVED: Cell<*mut Edict> = const { Cell::new(ptr::null_mut()) };
    /// The stand-in's behaviour: the full map load, or the panic case.
    static PANIC_CASE: Cell<bool> = const { Cell::new(false) };
    /// What the chained `OnFreeEntPrivateData` saw: the string it made, and whether its nested removal ran.
    static CHAIN: Cell<(c_int, bool)> = const { Cell::new((0, false)) };
    /// Checks that failed inside the stand-in (a panic cannot leave an `extern "C"` function).
    static FAILS: core::cell::RefCell<Vec<String>> = const { core::cell::RefCell::new(Vec::new()) };
}

/// `assert!` for code called from C: records the failure for the test to report.
macro_rules! check {
    ($c:expr $(, $($m:tt)*)?) => {
        if !$c {
            let msg = format!(concat!("line {}: ", stringify!($c)), line!());
            FAILS.with_borrow_mut(|f| f.push(msg));
        }
    };
}
macro_rules! check_eq {
    ($a:expr, $b:expr $(, $($m:tt)*)?) => {
        if $a != $b {
            let msg = format!("line {}: {} = {:?}, expected {:?}", line!(), stringify!($a), $a, $b);
            FAILS.with_borrow_mut(|f| f.push(msg));
        }
    };
}

/// The stand-in's read-only data, `MAKE_STRING`ed like a library's `.rodata` literals. It lives in a heap block
/// allocated right after the store's arena ([`StandIn::new`]): a `string_t` is a 32-bit offset from `pStringBase`,
/// which on a 64-bit host reaches only memory near the arena (test threads allocate from their own malloc arena,
/// far from the binary's statics). On i686, the real target, every address is reachable.
const NAMES: [u8; 40] = *b"info_target\0no_such_class\0Stand-in\0\0\0\0\0\0";
const INFO_TARGET: usize = 0;
const NO_SUCH_CLASS: usize = 12;
const DESCRIPTION: usize = 26;

/// The engine table, as the game's copy of the pointer.
fn eng() -> EngineFuncs {
    // SAFETY: set by GiveFnptrsToDll to the adapter's table, which outlives every call into the stand-in.
    unsafe { *ENG.get() }
}

fn globals() -> *mut GlobalVars {
    GLOBALS.get()
}

/// `MAKE_STRING(&NAMES[at])`: the offset from `pStringBase`, through integers as in C.
fn make_string(at: usize) -> c_int {
    // SAFETY: the adapter's globals.
    let base = unsafe { (*globals()).pStringBase } as usize;
    (RODATA.get() as usize + at).wrapping_sub(base) as c_int
}

/// `STRING(s)`: `pStringBase + s`, the address C computes. The stand-in knows both places a `string_t` can name (the
/// engine's arena and its own block) and derives the pointer from that allocation, so the test also runs under
/// `-Zmiri-strict-provenance` and Miri checks the adapter, not C's integer arithmetic.
///
/// # Safety
/// `s` must name a string the engine or the stand-in made.
unsafe fn string(s: c_int) -> &'static CStr {
    // SAFETY: the adapter's globals.
    let base = unsafe { (*globals()).pStringBase };
    let own = RODATA.get().cast::<c_char>();
    let addr = (base as usize).wrapping_add(s as isize as usize);
    let p = match addr.checked_sub(own as usize) {
        // SAFETY (offset): inside the stand-in's block.
        Some(off) if off < NAMES.len() => unsafe { own.add(off) },
        _ => base.wrapping_byte_offset(s as isize),
    };
    // SAFETY: by the caller.
    unsafe { CStr::from_ptr(p) }
}

/// A panic's text, whether it was a literal or formatted.
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default()
}

fn ed_of(pev: *mut EntVars) -> *mut Edict {
    // SAFETY: the engine set the back pointer when it initialised the record.
    unsafe { (*pev).pContainingEntity }
}

// ---- exports ----

unsafe extern "C" fn give_fnptrs(e: *mut EngineFuncs, g: *mut GlobalVars) {
    ENG.set(e);
    GLOBALS.set(g);
}

unsafe extern "C" fn game_init() {
    let e = eng();
    // A game-owned cvar (`CVAR_REGISTER`), and a pointer to an engine one.
    let c = Box::into_raw(Box::new(Cvar { name: c"test_cvar".as_ptr(), string: c"5".as_ptr(), flags: 0, value: 0.0, next: ptr::null_mut() }));
    TEST_CVAR.set(c);
    // SAFETY: the table's functions with valid arguments.
    unsafe {
        e.pfnCVarRegister.unwrap()(c);
        check_eq!((*c).value, 5.0, "linked: the engine's value");
        check_eq!(CStr::from_ptr((*c).string), c"5");
        let g = e.pfnCVarGetPointer.unwrap()(c"test_cvar".as_ptr());
        check_eq!(g, c, "the game's own struct for a variable it registered");
        check!(e.pfnCVarGetPointer.unwrap()(c"no_such_cvar".as_ptr()).is_null());
        TEST_MSG.set(e.pfnRegUserMsg.unwrap()(c"TestMsg".as_ptr(), -1));
    }
}

unsafe extern "C" fn get_hull_bounds(hull: c_int, mins: *mut f32, maxs: *mut f32) -> c_int {
    if hull != 0 {
        return 0;
    }
    // SAFETY: two `vec3_t`s from the engine.
    unsafe {
        *mins.cast::<[f32; 3]>() = [-16.0, -16.0, -36.0];
        *maxs.cast::<[f32; 3]>() = [16.0, 16.0, 36.0];
    }
    1
}

unsafe extern "C" fn description() -> *const c_char {
    // SAFETY: inside the stand-in's block.
    unsafe { RODATA.get().cast::<c_char>().add(DESCRIPTION) }
}

unsafe extern "C" fn key_value(ed: *mut Edict, kvd: *mut KeyValueData) {
    // SAFETY: the engine's KeyValueData for this call and a live record.
    unsafe {
        let k = CStr::from_ptr((*kvd).szKeyName).to_bytes();
        let v = CStr::from_ptr((*kvd).szValue);
        let pev = ptr::addr_of_mut!((*ed).v);
        match k {
            b"classname" => {
                check!((*kvd).szClassName.is_null(), "the classname key comes before the class step");
                (*pev).classname = eng().pfnAllocString.unwrap()(v.as_ptr());
            }
            b"spawnflags" => (*pev).spawnflags = v.to_str().unwrap().parse().unwrap(),
            b"origin" => {
                let o: Vec<f32> = v.to_str().unwrap().split(' ').map(|x| x.parse().unwrap()).collect();
                (*pev).origin = [o[0], o[1], o[2]];
            }
            _ => return,
        }
        (*kvd).fHandled = 1;
    }
}

/// `GetClassPtr`: the private block allocated through the engine, a marker written into it.
unsafe fn alloc_private(pev: *mut EntVars, size: c_long) {
    // SAFETY: the table's function on the record the class was called for.
    unsafe {
        let p = eng().pfnPvAllocEntPrivateData.unwrap()(ed_of(pev), size);
        check!(!p.is_null());
        check_eq!(p, (*ed_of(pev)).pvPrivateData, "the engine stored the block in the record");
        *p.cast::<u32>() = 0xC0FF_EE00;
    }
}

unsafe extern "C" fn class_worldspawn(pev: *mut EntVars) {
    // SAFETY: a record of the engine's block.
    unsafe { alloc_private(pev, 24) };
}
unsafe extern "C" fn class_info_target(pev: *mut EntVars) {
    // SAFETY: as above.
    unsafe { alloc_private(pev, 16) };
}
unsafe extern "C" fn class_spawner(pev: *mut EntVars) {
    // SAFETY: as above.
    unsafe { alloc_private(pev, 16) };
}
unsafe extern "C" fn class_chain(pev: *mut EntVars) {
    // SAFETY: as above.
    unsafe { alloc_private(pev, 16) };
}
unsafe extern "C" fn class_rejectme(pev: *mut EntVars) {
    // SAFETY: as above.
    unsafe { alloc_private(pev, 8) };
}

unsafe extern "C" fn spawn(ed: *mut Edict) -> c_int {
    let e = eng();
    // SAFETY: a live record; the table's functions with valid arguments.
    unsafe {
        let cls = string((*ed).v.classname).to_bytes();
        if cls == b"spawner" && PANIC_CASE.get() {
            return panic_case();
        }
        match cls {
            b"info_target" => {
                // `UTIL_SetOrigin`: the relink runs SetAbsBox nested.
                let org = (*ed).v.origin;
                e.pfnSetOrigin.unwrap()(ed, org.as_ptr());
            }
            b"spawner" => {
                // A temporary entity, moved and removed again (its OnFree nested in RemoveEntity).
                let t = e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET));
                check!(!t.is_null());
                if t.is_null() {
                    return 0;
                }
                check_eq!(*(*t).pvPrivateData.cast::<u32>(), 0xC0FF_EE00u32, "its class ran, nested");
                check_eq!(string((*t).v.classname), c"info_target", "the game's own string");
                let org = [32.0f32, 0.0, 8.0];
                e.pfnSetOrigin.unwrap()(t, org.as_ptr());
                check_eq!((*t).v.absmin, [31.0, -1.0, 7.0], "SetAbsBox wrote the abs box during the relink");
                e.pfnRemoveEntity.unwrap()(t);
                check!((*t).pvPrivateData.is_null(), "freed through OnFreeEntPrivateData");
                // One kept, named by a string in the stand-in's memory.
                let k = e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET));
                KEPT.set(k);
                // An unknown class: freed again, null.
                check!(e.pfnCreateNamedEntity.unwrap()(make_string(NO_SUCH_CLASS)).is_null());
                // Index conversions.
                let i = e.pfnIndexOfEdict.unwrap()(k);
                check_eq!(e.pfnPEntityOfEntIndex.unwrap()(i), k);
                check_eq!(e.pfnPEntityOfEntOffset.unwrap()(e.pfnEntOffsetOfPEntity.unwrap()(k)), k);
                let vars = e.pfnGetVarsOfEnt.unwrap()(k);
                check_eq!(e.pfnFindEntityByVars.unwrap()(vars), k);
                check_eq!(e.pfnIndexOfEdict.unwrap()(ptr::null()), 0);
                // Strings round trip through the arena.
                let s = e.pfnAllocString.unwrap()(c"a\\nb".as_ptr());
                check_eq!(string(s), c"a\nb", "escapes processed as SV_AllocString does");
                chained_on_free();
                chained_abs_box();
            }
            b"rejectme" => return -1,
            _ => {}
        }
    }
    0
}

/// `OnFreeEntPrivateData` re-entering the engine (review H2): two entities of class `chain`, the first marked; its
/// removal runs `OnFreeEntPrivateData`, which allocates a string, sends a message and removes the second, whose own
/// `OnFreeEntPrivateData` runs nested in that.
unsafe fn chained_on_free() {
    let e = eng();
    // SAFETY: the table's functions with valid arguments, on records the engine made.
    unsafe {
        let a = e.pfnCreateNamedEntity.unwrap()(e.pfnAllocString.unwrap()(c"chain".as_ptr()));
        let b = e.pfnCreateNamedEntity.unwrap()(e.pfnAllocString.unwrap()(c"chain".as_ptr()));
        check!(!a.is_null() && !b.is_null());
        if a.is_null() || b.is_null() {
            return;
        }
        (*a).v.spawnflags = CHAIN_ON_FREE;
        PARTNER.set(b);
        e.pfnRemoveEntity.unwrap()(a);
        check!((*a).pvPrivateData.is_null(), "the first freed after its OnFree returned");
        check!((*b).pvPrivateData.is_null(), "the second freed inside the first's OnFree");
        check!((*b).free != 0, "and removed");
        let (s, nested) = CHAIN.get();
        check!(nested, "the nested removal ran");
        check_eq!(string(s), c"made in OnFree", "a string made inside OnFree, still readable");
    }
}

/// `SetAbsBox` re-entering the engine (review H2): a marked entity's `SetAbsBox` moves another entity, whose own
/// `SetAbsBox` runs nested in that `SetOrigin`.
unsafe fn chained_abs_box() {
    let e = eng();
    // SAFETY: the table's functions with valid arguments, on records the engine made.
    unsafe {
        let moved = e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET));
        let mover = e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET));
        check!(!moved.is_null() && !mover.is_null());
        if moved.is_null() || mover.is_null() {
            return;
        }
        MOVED.set(moved);
        (*mover).v.spawnflags = CHAIN_ABS_BOX;
        let org = [0.0f32, 32.0, 8.0];
        e.pfnSetOrigin.unwrap()(mover, org.as_ptr());
        check_eq!((*moved).v.origin, [64.0, 0.0, 8.0], "moved from inside the mover's SetAbsBox");
        check_eq!((*moved).v.absmin, [63.0, -1.0, 7.0], "its own SetAbsBox ran, nested");
        check_eq!((*mover).v.absmin, [-1.0, 31.0, 7.0], "and the mover's box is its own");
    }
}

/// The panic case: a chained `OnFreeEntPrivateData` whose `AllocString` panics inside the adapter (injected). The
/// panic must not cross into C: the call returns 0, the adapter is poisoned, the nested removal and every later
/// engine call are refused, and the panic is re-raised once C has returned to Rust.
unsafe fn panic_case() -> c_int {
    let e = eng();
    // SAFETY: the table's functions with valid arguments, on records the engine made.
    unsafe {
        let a = e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET));
        let b = e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET));
        check!(!a.is_null() && !b.is_null());
        if a.is_null() || b.is_null() {
            return 0;
        }
        (*a).v.spawnflags = CHAIN_ON_FREE;
        PARTNER.set(b);
        report::testkit::panic_at_next(67);
        e.pfnRemoveEntity.unwrap()(a);
        check!(!(*b).pvPrivateData.is_null() && (*b).free == 0, "the nested removal was refused: b is untouched");
        check!(e.pfnCreateNamedEntity.unwrap()(make_string(INFO_TARGET)).is_null(), "refused while poisoned");
    }
    0
}

/// `SetAbsBox` (as ReGameDLL's `SetObjectCollisionBox` for a point entity): one unit around the bounds. With
/// spawnflag 256 it also allocates a string (the engine context is lent on, so it may: section 20.2); with
/// [`CHAIN_ABS_BOX`] it moves another entity.
unsafe extern "C" fn set_abs_box(ed: *mut Edict) {
    // SAFETY: a live record; the engine holds no reference to it during the hook.
    unsafe {
        let v = &mut (*ed).v;
        for i in 0..3 {
            v.absmin[i] = v.origin[i] + v.mins[i] - 1.0;
            v.absmax[i] = v.origin[i] + v.maxs[i] + 1.0;
        }
        let flags = v.spawnflags;
        if flags & 256 != 0 {
            let s = eng().pfnAllocString.unwrap()(c"made in SetAbsBox".as_ptr());
            check!(s != 0, "an engine call from SetAbsBox works on the lent context");
            check_eq!(string(s), c"made in SetAbsBox");
        }
        if flags & CHAIN_ABS_BOX != 0 {
            let org = [64.0f32, 0.0, 8.0];
            eng().pfnSetOrigin.unwrap()(MOVED.get(), org.as_ptr());
        }
    }
}

unsafe extern "C" fn on_free(ed: *mut Edict) {
    FREED.set(FREED.get() + 1);
    // SAFETY: a live record, before the engine frees its block.
    if !unsafe { (*ed).pvPrivateData }.is_null() {
        FREED_WITH_DATA.set(FREED_WITH_DATA.get() + 1);
    }
    // SAFETY: as above.
    if unsafe { (*ed).v.spawnflags } & CHAIN_ON_FREE != 0 {
        let e = eng();
        // SAFETY: the table's functions with valid arguments; the partner is a record the engine made.
        unsafe {
            check!(!(*ed).pvPrivateData.is_null(), "OnFree runs before the engine frees the block");
            let s = e.pfnAllocString.unwrap()(c"made in OnFree".as_ptr());
            if PANIC_CASE.get() {
                check_eq!(s, 0, "the panicking call returns its failure value to C");
            }
            e.pfnMessageBegin.unwrap()(3, TEST_MSG.get(), ptr::null(), ptr::null_mut());
            e.pfnWriteByte.unwrap()(9);
            e.pfnMessageEnd.unwrap()();
            let b = PARTNER.get();
            e.pfnRemoveEntity.unwrap()(b);
            CHAIN.set((s, (*b).pvPrivateData.is_null()));
        }
    }
}

unsafe extern "C" fn server_activate(_edicts: *mut Edict, count: c_int, maxclients: c_int) {
    ACTIVATED.set((count, maxclients));
    let e = eng();
    // SAFETY: the table's functions with valid arguments.
    unsafe {
        let info = e.pfnGetInfoKeyBuffer.unwrap()(e.pfnPEntityOfEntIndex.unwrap()(0));
        e.pfnSetKeyValue.unwrap()(info, c"pmove".as_ptr() as *mut c_char, c"1.0".as_ptr() as *mut c_char);
        check_eq!(CStr::from_ptr(e.pfnInfoKeyValue.unwrap()(info, c"pmove".as_ptr())), c"1.0");
        // A message into the sign-on.
        e.pfnMessageBegin.unwrap()(3, TEST_MSG.get(), ptr::null(), ptr::null_mut());
        e.pfnWriteByte.unwrap()(7);
        e.pfnWriteString.unwrap()(c"hi".as_ptr());
        e.pfnMessageEnd.unwrap()();
        // The engine changes a cvar; the game's struct follows.
        e.pfnCVarSetFloat.unwrap()(c"test_cvar".as_ptr(), 2.5);
        let c = TEST_CVAR.get();
        check_eq!((*c).value, 2.5);
        check_eq!(CStr::from_ptr((*c).string), c"2.5");
        check_eq!(e.pfnCVarGetFloat.unwrap()(c"test_cvar".as_ptr()), 2.5);
    }
}

unsafe extern "C" fn start_frame() {
    FRAMES.set(FRAMES.get() + 1);
}

unsafe extern "C" fn reset_global_state() {}
unsafe extern "C" fn server_deactivate() {}

struct StandIn;

impl StandIn {
    /// Allocates the stand-in's read-only block (see [`NAMES`]); freed by [`StandIn::free`].
    fn new() -> StandIn {
        RODATA.set(Box::into_raw(Box::new(NAMES)));
        StandIn
    }

    fn free() {
        // SAFETY: from `Box::into_raw` in `new`; the game no longer runs.
        drop(unsafe { Box::from_raw(RODATA.replace(ptr::null_mut())) });
    }
}

// SAFETY: the readable span is the stand-in's block, freed only after the game is dropped; not process-global: no code
// reaches the stand-in once its `CGame` is gone.
unsafe impl GameLibrary for StandIn {
    unsafe fn give_fnptrs(&self, eng: *mut EngineFuncs, globals: *mut GlobalVars) -> bool {
        // SAFETY: by the trait's contract.
        unsafe { give_fnptrs(eng, globals) };
        true
    }
    unsafe fn new_dll_functions(&self, table: *mut NewDllFunctions) -> bool {
        // SAFETY: a writable table.
        unsafe { (*table).pfnOnFreeEntPrivateData = Some(on_free) };
        true
    }
    unsafe fn entity_api(&self, table: *mut DllFunctions) -> bool {
        // SAFETY: a writable table.
        let t = unsafe { &mut *table };
        t.pfnGameInit = Some(game_init);
        t.pfnGetHullBounds = Some(get_hull_bounds);
        t.pfnGetGameDescription = Some(description);
        t.pfnKeyValue = Some(key_value);
        t.pfnSpawn = Some(spawn);
        t.pfnSetAbsBox = Some(set_abs_box);
        t.pfnServerActivate = Some(server_activate);
        t.pfnServerDeactivate = Some(server_deactivate);
        t.pfnStartFrame = Some(start_frame);
        t.pfnResetGlobalState = Some(reset_global_state);
        true
    }
    fn class(&self, name: &CStr) -> Option<ClassFn> {
        match name.to_bytes() {
            b"worldspawn" => Some(class_worldspawn),
            b"info_target" => Some(class_info_target),
            b"spawner" => Some(class_spawner),
            b"rejectme" => Some(class_rejectme),
            b"chain" => Some(class_chain),
            _ => None,
        }
    }
    fn readable_spans(&self) -> Vec<(*const u8, usize)> {
        vec![(RODATA.get() as *const u8, NAMES.len())]
    }
    fn describe(&self) -> String {
        "stand-in".into()
    }
}

fn map() -> Vec<u8> {
    let lump = "{\n\"classname\" \"worldspawn\"\n}\n\
                {\n\"classname\" \"info_target\"\n\"origin\" \"8 8 8\"\n}\n\
                {\n\"classname\" \"spawner\"\n}\n\
                {\n\"classname\" \"info_target\"\n\"spawnflags\" \"256\"\n\"origin\" \"0 0 16\"\n}\n\
                {\n\"classname\" \"rejectme\"\n}\n\
                {\n\"classname\" \"unknown_thing\"\n}\n";
    let mut b = csrs_bsp::testkit::Builder::minimal();
    b.entities = lump.as_bytes().to_vec();
    b.entities.push(0);
    b.bytes()
}

#[test]
fn the_stand_in_loads_a_map_through_the_c_boundary() {
    let _ = report::take();
    let mut store = CEdictStore::new(64, 4096).unwrap();
    let mut game = CGame::new(Rc::new(StandIn::new()), &mut store, Config { call_log: true, ..Config::default() }).unwrap();
    assert_eq!(CGame::new(Rc::new(StandIn), &mut store, Config::default()).unwrap_err(), LoadError::InUse, "one game per thread");
    let mut e = Engine::new(store, Settings { max_clients: 1, max_edicts: 64, ..Settings::default() }, 1);
    e.set_legacy_hooks(game.legacy_hooks());
    e.init(&mut game);
    assert_eq!(game.hull(0), Some(([-16.0, -16.0, -36.0], [16.0, 16.0, 36.0])));
    e.load_map(&mut game, "boundary", &map()).unwrap();
    e.frame(&mut game);
    e.frame(&mut game);

    let r = report::snapshot();
    let fails = FAILS.take();
    assert!(fails.is_empty(), "stand-in checks failed: {fails:#?}\nnotes: {:#?}", r.notes);
    assert!(r.panics.is_empty(), "{:?}", r.panics);
    assert_eq!(r.unsupported.iter().sum::<u64>(), 0, "{:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "{:?}", r.notes);
    assert_eq!(r.refused_total, 0, "nothing refused: every nested call had the lent context ({:?})", r.notes);
    assert_eq!(r.refused_poisoned, 0);
    assert_eq!(r.unresolved_strings + r.non_utf8_strings + r.arena_full, 0, "{:?}", r.notes);
    assert!(FRAMES.get() >= 2);
    let (count, maxclients) = ACTIVATED.get();
    assert_eq!(maxclients, 1);

    // Nesting: the hooks ran one level inside the engine services that caused them.
    let log = &r.log;
    let nested_under = |outer: &str, inner: &str| {
        log.windows(2).any(|w| w[0].name == outer && w[1].name == inner && w[1].depth == w[0].depth + 1)
    };
    assert!(nested_under("eng.RemoveEntity", "new.OnFreeEntPrivateData"));
    assert!(nested_under("eng.CreateNamedEntity", "eng.PvAllocEntPrivateData"));
    assert!(nested_under("eng.SetOrigin", "dll.SetAbsBox"));
    assert!(log.iter().any(|l| l.name == "dll.KeyValue" && l.depth == 0));
    // The chains (review H2): each step one level inside the one before, with nothing in between returning.
    let chain = |names: &[&str]| {
        (0..log.len()).any(|i| {
            let mut at = i;
            log[i].name == names[0]
                && names[1..].iter().all(|n| {
                    let d = log[at].depth;
                    match (at + 1..log.len()).take_while(|&k| log[k].depth > d).find(|&k| log[k].name == *n && log[k].depth == d + 1) {
                        Some(k) => {
                            at = k;
                            true
                        }
                        None => false,
                    }
                })
        })
    };
    assert!(chain(&["eng.RemoveEntity", "new.OnFreeEntPrivateData", "eng.AllocString"]), "a string made in OnFree");
    assert!(chain(&["eng.RemoveEntity", "new.OnFreeEntPrivateData", "eng.MessageBegin"]), "a message sent from OnFree");
    assert!(
        chain(&["eng.RemoveEntity", "new.OnFreeEntPrivateData", "eng.RemoveEntity", "new.OnFreeEntPrivateData"]),
        "a removal from OnFree, its OnFree nested"
    );
    assert!(chain(&["eng.SetOrigin", "dll.SetAbsBox", "eng.AllocString"]), "a string made in SetAbsBox");
    assert!(chain(&["eng.SetOrigin", "dll.SetAbsBox", "eng.SetOrigin", "dll.SetAbsBox"]), "a move from SetAbsBox, nested");

    // The engine reads what the game wrote: its strings (the arena's and its own), its records.
    let store = e.store();
    let world = store.get(0).unwrap();
    assert_eq!(store.string(world.classname()), "worldspawn");
    let kept = store.slot_of(KEPT.get()).expect("the kept entity is a record");
    assert_eq!(store.string(store.get(kept).unwrap().classname()), "info_target", "MAKE_STRING of the game's data");
    // Slots in play: the last live one + 1 (the kept entity reused the removed temporary's slot: C allows reuse
    // while loading, `freetime < 2`).
    let last_live = (0..64).filter(|&i| store.slot_in_use(i)).max().unwrap();
    assert_eq!(count as usize, last_live + 1, "ServerActivate counts the slots in play");
    assert_eq!(kept, 4, "the removed temporary's slot, reused");
    assert_eq!(game.serverinfo(), "\\pmove\\1.0");
    let live = store.private_blocks();
    assert!(live >= 6, "world, two info_targets, spawner, the kept one, the moved and the mover: {live}");

    // Deactivation frees every slot through the game.
    let before = FREED_WITH_DATA.get();
    e.deactivate(&mut game);
    assert_eq!(e.store().private_blocks(), 0, "every private block freed");
    assert_eq!(FREED_WITH_DATA.get() - before, live as u32, "each one through OnFreeEntPrivateData, before the free");
    assert_eq!(report::snapshot().panics.len(), 0);
    drop(game);
    drop(e);
    // SAFETY: the stand-in's cvar, no longer linked.
    drop(unsafe { Box::from_raw(TEST_CVAR.get()) });
    StandIn::free();
}

/// A panic in a trampoline nested two calls deep (engine → `Spawn` → `RemoveEntity` → `OnFreeEntPrivateData` →
/// `AllocString`) is contained (review M2): C sees the slot's failure value, every later call from C is refused,
/// and the panic surfaces in Rust, from the call into the game, once C has returned.
#[test]
fn a_panic_in_a_nested_trampoline_poisons_and_is_re_raised_in_rust() {
    let _ = report::take();
    PANIC_CASE.set(true);
    let mut store = CEdictStore::new(64, 4096).unwrap();
    let mut game = CGame::new(Rc::new(StandIn::new()), &mut store, Config { call_log: true, ..Config::default() }).unwrap();
    let mut e = Engine::new(store, Settings { max_clients: 1, max_edicts: 64, ..Settings::default() }, 1);
    e.set_legacy_hooks(game.legacy_hooks());
    e.init(&mut game);
    let freed_before = FREED.get();
    let got = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| e.load_map(&mut game, "boundary", &map())));
    let payload = got.expect_err("the panic reaches the Rust caller");
    let text = panic_text(&*payload);
    assert!(text.contains("injected panic in engine slot 67"), "the original panic, re-raised: {text:?}");
    let r = report::snapshot();
    let fails = FAILS.take();
    assert!(fails.is_empty(), "stand-in checks failed: {fails:#?}\nnotes: {:#?}", r.notes);
    assert_eq!(r.panics.len(), 1, "reported once, though it passed through two guards: {:?}", r.panics);
    assert!(r.refused_poisoned >= 2, "the nested removal and the later create were refused: {}", r.refused_poisoned);
    assert_eq!(FREED.get() - freed_before, 1, "only the first OnFree ran; the second removal never happened");
    assert!(report::is_poisoned());
    // Every later call into the game is refused in Rust, before any C frame. (After a panic has unwound through it
    // the engine itself is not usable either: its debug build refuses first, with its re-entry check. The server
    // stops; nothing more is expected to work.)
    let logged = report::snapshot().log.len();
    let again = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| e.load_map(&mut game, "boundary", &map())));
    let text = panic_text(&*again.expect_err("a poisoned adapter refuses further calls"));
    assert!(text.contains("poisoned") || text.contains("re-entry"), "{text}");
    assert_eq!(report::snapshot().log.len(), logged, "no call reached C");
    drop(game);
    drop(e);
    // SAFETY: the stand-in's cvar, no longer linked.
    drop(unsafe { Box::from_raw(TEST_CVAR.get()) });
    StandIn::free();
}

/// The game carries C behaviour the engine must run (`SetAbsBox`, `OnFreeEntPrivateData`): it refuses to run until
/// its legacy hooks are installed on the engine.
#[test]
fn the_game_refuses_to_run_without_its_legacy_hooks() {
    let mut store = CEdictStore::new(64, 4096).unwrap();
    let mut game = CGame::new(Rc::new(StandIn::new()), &mut store, Config::default()).unwrap();
    let mut e = Engine::new(store, Settings { max_clients: 1, max_edicts: 64, ..Settings::default() }, 1);
    let got = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| e.init(&mut game)));
    let text = panic_text(&*got.expect_err("refused"));
    assert!(text.contains("legacy_hooks"), "{text}");
    drop(game);
    drop(e);
    StandIn::free();
}
