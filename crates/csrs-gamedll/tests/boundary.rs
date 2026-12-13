// SPDX-License-Identifier: GPL-3.0-or-later
//! The adapter's C boundary without the real library: a stand-in written in Rust with C's shapes (exported
//! `extern "C"` functions, a copy of the engine table pointer, `MAKE_STRING` of its own static data, `pStringBase`
//! arithmetic, writes through edict pointers), driven by the real engine on the testkit map. Runs natively and under
//! Miri (`experiments/miri/run.sh`'s image), which checks the pointer rules of `docs/game-interface.md` section 17.4
//! on every path the stand-in takes:
//!
//! - class functions that allocate private data through the table while the context is published;
//! - `Spawn` creating, moving and removing entities: `SetAbsBox` and `OnFreeEntPrivateData` run nested inside
//!   engine services, with the context withdrawn;
//! - a hook that tries to re-enter the engine and is refused;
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
use csrs_game::{EntityStore, Record};
use csrs_gamedll::library::ClassFn;
use csrs_gamedll::{report, CEdictStore, CGame, Config, GameLibrary, LoadError};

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
unsafe extern "C" fn class_rejectme(pev: *mut EntVars) {
    // SAFETY: as above.
    unsafe { alloc_private(pev, 8) };
}

unsafe extern "C" fn spawn(ed: *mut Edict) -> c_int {
    let e = eng();
    // SAFETY: a live record; the table's functions with valid arguments.
    unsafe {
        let cls = string((*ed).v.classname).to_bytes();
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
            }
            b"rejectme" => return -1,
            _ => {}
        }
    }
    0
}

/// `SetAbsBox` (as ReGameDLL's `SetObjectCollisionBox` for a point entity): one unit around the bounds. With
/// spawnflag 256 it also tries to allocate a string, which the engine refuses during a hook.
unsafe extern "C" fn set_abs_box(ed: *mut Edict) {
    // SAFETY: a live record; the engine holds no reference to it during the hook.
    unsafe {
        let v = &mut (*ed).v;
        for i in 0..3 {
            v.absmin[i] = v.origin[i] + v.mins[i] - 1.0;
            v.absmax[i] = v.origin[i] + v.maxs[i] + 1.0;
        }
        if v.spawnflags & 256 != 0 {
            check_eq!(eng().pfnAllocString.unwrap()(c"refused".as_ptr()), 0, "no engine call from a hook");
        }
    }
}

unsafe extern "C" fn on_free(ed: *mut Edict) {
    FREED.set(FREED.get() + 1);
    // SAFETY: a live record, before the engine frees its block.
    if !unsafe { (*ed).pvPrivateData }.is_null() {
        FREED_WITH_DATA.set(FREED_WITH_DATA.get() + 1);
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

impl GameLibrary for StandIn {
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
    assert_eq!((r.refused[67], r.refused_total), (1, 1), "only the hook's AllocString was refused");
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

    // The engine reads what the game wrote: its strings (the arena's and its own), its records.
    let store = e.store();
    let world = store.get(0).unwrap();
    assert_eq!(store.string(world.classname()), "worldspawn");
    let kept = csrs_gamedll::region::current().index_of(KEPT.get()).expect("the kept entity is a record");
    assert_eq!(store.string(store.get(kept).unwrap().classname()), "info_target", "MAKE_STRING of the game's data");
    // Slots in play: the last live one + 1 (the kept entity reused the removed temporary's slot: C allows reuse
    // while loading, `freetime < 2`).
    let region = csrs_gamedll::region::current();
    let last_live = (0..64).filter(|&i| region.is_valid(i)).max().unwrap();
    assert_eq!(count as usize, last_live + 1, "ServerActivate counts the slots in play");
    assert_eq!(kept, 4, "the removed temporary's slot, reused");
    assert_eq!(game.serverinfo(), "\\pmove\\1.0");
    let mem = store.memory();
    let live = mem.private_count();
    assert!(live >= 4, "world, two info_targets, spawner, the kept one: {live}");

    // Deactivation frees every slot through the game.
    let before = FREED_WITH_DATA.get();
    e.deactivate(&mut game);
    assert_eq!(mem.private_count(), 0, "every private block freed");
    assert_eq!(FREED_WITH_DATA.get() - before, live as u32, "each one through OnFreeEntPrivateData, before the free");
    assert_eq!(report::snapshot().panics.len(), 0);
    drop(game);
    drop(e);
    // SAFETY: the stand-in's cvar, no longer linked.
    drop(unsafe { Box::from_raw(TEST_CVAR.get()) });
    StandIn::free();
}
