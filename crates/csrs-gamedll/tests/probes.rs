// SPDX-License-Identifier: GPL-3.0-or-later
//! The independent review's probes (`docs/s4-task6b-independent-review.md`, appendix A), kept as regression tests
//! (task 6b-R). Before the remediation P1, P2, P4, P5 and P6 were undefined behaviour reachable from safe code; Miri
//! runs this file under Stacked Borrows and under Tree Borrows (`experiments/miri/run.sh`).
//!
//! - P1, P2, P3 (review C2): a record whose field names the record itself, through the safe API and through a C
//!   write. Fixed by records that cover `entvars_t` only.
//! - P4 (review C1): the store dropped while its game lives. Fixed by joint ownership of the C memory.
//! - P5 and P6 (review H1): a `Region` kept past its store, and an arbitrary span made readable. No longer
//!   expressible: `Region` and `CMemory` are crate-private (the `compile_fail` examples on [`CEdictStore`]); the
//!   runtime part of P6 (a `string_t` naming no known memory) is checked here to fail closed.
//!
//! Each probe runs on its own thread: the C store's region and the adapter are per thread, and a leaked hosting
//! (process-global library) keeps its thread's region for good.

use core::ffi::CStr;
use core::ptr;
use std::rc::Rc;

use csrs_abi::tables::{DllFunctions, EngineFuncs, NewDllFunctions};
use csrs_abi::types::{Edict, EntVars, GlobalVars};
use csrs_game::{EntityId, EntityStore, Record, StrId, StringStore};
use csrs_gamedll::{report, CEdict, CEdictStore, CGame, ClassFn, Config, GameLibrary, StoreError};

fn isolated(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(f).join().unwrap();
}

/// A store with slots 0..4 in use, serial 7.
fn store() -> CEdictStore {
    let mut s = CEdictStore::new(8, 256).unwrap();
    s.grow_to(4);
    for i in 0..4 {
        s.slot_init(i, 7);
    }
    s
}

/// The `edict_t *` C holds for a record: its `pContainingEntity`, which the engine set from the block's raw base when
/// it initialised the record. Read inside the record's own range, like any field.
fn c_pointer(r: &CEdict) -> *mut Edict {
    // SAFETY: `CEdict` is a transparent `UnsafeCell<EntVars>`; this reads one field within the reference's range.
    unsafe { (*(r as *const CEdict as *const EntVars)).pContainingEntity }
}

/// P1: a record's owner set to itself through the safe API, then read back.
#[test]
fn p1_a_record_that_owns_itself_through_the_safe_api() {
    isolated(|| {
        let mut s = store();
        let me = EntityId::new(1, 7);
        let r = s.get_mut(1).unwrap();
        r.set_owner(Some(me));
        assert_eq!(r.owner(), Some(me));
        r.set_health(1.0);
        assert_eq!(s.get(1).unwrap().owner(), Some(me));
    });
}

/// P2: C writes `pev->owner = ENT(pev)`; Rust then reads the owner through a `&mut` record and writes another field
/// through the same reference.
#[test]
fn p2_a_c_write_of_a_self_owner_then_a_mut_record() {
    isolated(|| {
        let mut s = store();
        let ed = c_pointer(s.get(1).unwrap());
        // SAFETY: what C does: a write through its own edict pointer, with no Rust reference to the record live.
        unsafe { (*ed).v.owner = ed };
        let r = s.get_mut(1).unwrap();
        assert_eq!(r.owner(), Some(EntityId::new(1, 7)));
        r.set_health(1.0);
        assert_eq!(r.health(), 1.0);
        // SAFETY: as above; C reads what Rust wrote.
        assert_eq!(unsafe { (*ed).v.health }, 1.0);
    });
}

/// P3 (the control): as P2 with another record as the owner.
#[test]
fn p3_another_record_as_owner() {
    isolated(|| {
        let mut s = store();
        let other = c_pointer(s.get(2).unwrap());
        let ed = c_pointer(s.get(1).unwrap());
        // SAFETY: as in P2.
        unsafe { (*ed).v.owner = other };
        let r = s.get_mut(1).unwrap();
        assert_eq!(r.owner(), Some(EntityId::new(2, 7)));
        r.set_owner(Some(EntityId::new(3, 7)));
        r.set_health(2.0);
        assert_eq!(s.get(1).unwrap().owner(), Some(EntityId::new(3, 7)));
    });
}

// ---- P4: a library that keeps `gpGlobals` and reads the string base ----

thread_local! {
    static GLOBALS: core::cell::Cell<*mut GlobalVars> = const { core::cell::Cell::new(ptr::null_mut()) };
}

unsafe extern "C" fn give(_e: *mut EngineFuncs, g: *mut GlobalVars) {
    GLOBALS.set(g);
}

/// What P4's library does in `GameInit`: read `*gpGlobals->pStringBase`.
fn read_string_base() -> u8 {
    // SAFETY: the adapter's globals, kept by the "library" as C does; the arena's first byte, which must still be
    // allocated.
    unsafe { *(*GLOBALS.get()).pStringBase.cast::<u8>() }
}

struct Keeper {
    global: bool,
}

// SAFETY: no readable spans; `process_global` is what each probe asks for, and the stand-in's state (one thread-local
// pointer) is only read by the probe itself.
unsafe impl GameLibrary for Keeper {
    unsafe fn give_fnptrs(&self, eng: *mut EngineFuncs, globals: *mut GlobalVars) -> bool {
        // SAFETY: by the trait's contract.
        unsafe { give(eng, globals) };
        true
    }
    unsafe fn new_dll_functions(&self, _table: *mut NewDllFunctions) -> bool {
        true
    }
    unsafe fn entity_api(&self, _table: *mut DllFunctions) -> bool {
        true
    }
    fn class(&self, _name: &CStr) -> Option<ClassFn> {
        None
    }
    fn readable_spans(&self) -> Vec<(*const u8, usize)> {
        Vec::new()
    }
    fn describe(&self) -> String {
        "P4 keeper".into()
    }
    fn process_global(&self) -> bool {
        self.global
    }
}

/// P4: the store dropped while its game lives. The memory the library holds stays allocated, and no second store
/// can take the thread while it does; with a stand-in that is not process-global, dropping the game releases it.
#[test]
fn p4_the_store_dropped_while_its_game_lives() {
    isolated(|| {
        let mut a = CEdictStore::new(8, 256).unwrap();
        let game = CGame::new(Rc::new(Keeper { global: false }), &mut a, Config::default()).unwrap();
        drop(a);
        assert_eq!(read_string_base(), 0, "the arena is still allocated: the game shares it");
        assert_eq!(CEdictStore::new(8, 256).unwrap_err(), StoreError::RegionInUse, "no store B while A's memory lives");
        drop(game);
        CEdictStore::new(8, 256).expect("released with its last owner");
    });
}

/// P4 with a process-global library (a real shared object): its memory is never freed, the thread's region stays
/// taken for good. Leaks on purpose (rule 7), so Miri's leak check is not asked to accept it.
#[test]
#[cfg_attr(miri, ignore = "leaks on purpose (rule 7)")]
fn p4_a_process_global_library_keeps_its_memory_for_good() {
    isolated(|| {
        let mut a = CEdictStore::new(8, 256).unwrap();
        let game = CGame::new(Rc::new(Keeper { global: true }), &mut a, Config::default()).unwrap();
        drop(game);
        drop(a);
        assert_eq!(read_string_base(), 0, "still allocated after both are gone");
        assert_eq!(CEdictStore::new(8, 256).unwrap_err(), StoreError::RegionInUse);
    });
}

/// P6, runtime part: a `string_t` naming memory outside the arena and every known region (here address 1, never
/// mapped) reads as empty, is counted, and never becomes a reference to memory the adapter does not own (on the real
/// target the fault-free copy reports it unreadable; off target there is no such read: it fails closed).
#[test]
fn p6_a_string_outside_known_memory_fails_closed() {
    isolated(|| {
        let mut s = store();
        let game = CGame::new(Rc::new(Keeper { global: false }), &mut s, Config::default()).unwrap();
        // SAFETY: the adapter's globals, as the library keeps them; only the pointer value is read.
        let base = unsafe { (*GLOBALS.get()).pStringBase } as usize;
        let before = report::snapshot().unresolved_strings;
        let unmapped = StrId::from_bits(1usize.wrapping_sub(base) as u32);
        assert_eq!(&*s.string_bytes(unmapped), b"");
        assert_eq!(report::snapshot().unresolved_strings, before + 1);
        drop(game);
    });
}
