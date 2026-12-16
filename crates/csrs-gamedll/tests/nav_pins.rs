// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R6 (review M2, 11.3): a navigation mesh reaches the game library only if its path, size and SHA-256 are
//! pinned (`refs/upstream/nav-meshes.tsv`), or with the operator's explicit override. A stand-in asks for files
//! through `LoadFileForMe`, as zBot's `SteamFile` does. The real meshes are game-derived and not in Git, so the mesh
//! here is unpinned; `navpin`'s unit tests cover pinned bytes and one changed byte against a pin table, and the
//! real-library bot tests load the pinned meshes (`tests/bots.rs`, `tests/zbot_ref.rs`, with `CSRS_REQUIRE_INPUTS`).

use core::cell::Cell;
use core::ffi::{c_int, CStr};
use core::ptr;
use std::rc::Rc;

use csrs_abi::tables::{DllFunctions, EngineFuncs, NewDllFunctions};
use csrs_abi::types::{EntVars, GlobalVars};
use csrs_engine::{Engine, MemResources, Settings};
use csrs_gamedll::{report, CEdictStore, CGame, ClassFn, Config, GameLibrary};

thread_local! {
    static ENG: Cell<*const EngineFuncs> = const { Cell::new(ptr::null()) };
    /// What `LoadFileForMe` answered: (mesh length or -1 for null, text-file length or -1).
    static SEEN: Cell<Option<(c_int, c_int)>> = const { Cell::new(None) };
}

unsafe fn load(name: &CStr) -> c_int {
    // SAFETY: the engine's table, copied at `give_fnptrs`; called inside the frame with the context lent.
    let e = unsafe { &*ENG.get() };
    let mut len = 0;
    let p = unsafe { e.pfnLoadFileForMe.unwrap()(name.as_ptr(), &mut len) };
    if p.is_null() {
        return -1;
    }
    unsafe { e.pfnFreeFile.unwrap()(p.cast()) };
    len
}

unsafe extern "C" fn start_frame() {
    if SEEN.get().is_none() {
        // SAFETY: as `load`.
        SEEN.set(Some(unsafe { (load(c"maps\\de_x.nav"), load(c"maps\\de_x.txt")) }));
    }
}

unsafe extern "C" fn worldspawn(_pev: *mut EntVars) {}

struct NavLib;

// SAFETY: no readable spans; nothing reaches the stand-in once its `CGame` is gone.
unsafe impl GameLibrary for NavLib {
    unsafe fn give_fnptrs(&self, eng: *mut EngineFuncs, _globals: *mut GlobalVars) -> bool {
        ENG.set(eng);
        true
    }
    unsafe fn new_dll_functions(&self, _table: *mut NewDllFunctions) -> bool {
        true
    }
    unsafe fn entity_api(&self, table: *mut DllFunctions) -> bool {
        // SAFETY: a writable table.
        unsafe { (*table).pfnStartFrame = Some(start_frame) };
        true
    }
    fn class(&self, name: &CStr) -> Option<ClassFn> {
        (name.to_bytes() == b"worldspawn").then_some(worldspawn as ClassFn)
    }
    fn readable_spans(&self) -> Vec<(*const u8, usize)> {
        Vec::new()
    }
    fn describe(&self) -> String {
        "nav-pin stand-in".into()
    }
}

/// One frame of the stand-in with an unpinned mesh and a text file present; what it was lent, and the notes.
fn run(allow_unpinned_nav: bool) -> ((c_int, c_int), Vec<String>) {
    std::thread::spawn(move || {
        let _ = report::take();
        let mut store = CEdictStore::new(16, 1024).unwrap();
        let mut game = CGame::new(Rc::new(NavLib), &mut store, Config { call_log: true, allow_unpinned_nav, ..Config::default() }).unwrap();
        let mut e = Engine::new(store, Settings { max_clients: 1, max_edicts: 16, ..Settings::default() }, 1);
        e.set_legacy_hooks(game.legacy_hooks());
        let mut files = MemResources::default();
        files.files.insert("maps\\de_x.nav".into(), vec![0xfe; 300]);
        files.files.insert("maps\\de_x.txt".into(), b"hello".to_vec());
        e.set_resources(Box::new(files));
        e.init(&mut game);
        let mut b = csrs_bsp::testkit::Builder::minimal();
        b.entities = b"{\n\"classname\" \"worldspawn\"\n\"wad\" \"\"\n}\n\0".to_vec();
        e.load_map(&mut game, "de_x", &b.bytes()).unwrap();
        for _ in 0..3 {
            e.frame(&mut game);
        }
        let r = report::snapshot();
        (SEEN.get().unwrap_or_else(|| panic!("StartFrame did not run: {:?} {:?} {:?}", e.state(), r.notes, r.panics)), r.notes)
    })
    .join()
    .unwrap()
}

#[test]
fn an_unpinned_mesh_is_refused_before_the_library_sees_it() {
    let ((nav, txt), notes) = run(false);
    assert_eq!(nav, -1, "the library is told the mesh does not exist");
    assert_eq!(txt, 5, "other files are lent as before");
    assert!(notes.iter().any(|n| n.contains("refused navigation mesh maps\\de_x.nav") && n.contains("not pinned")), "{notes:?}");
}

#[test]
fn the_override_lends_an_unpinned_mesh() {
    let ((nav, txt), notes) = run(true);
    assert_eq!((nav, txt), (300, 5));
    assert!(!notes.iter().any(|n| n.contains("refused navigation mesh")), "{notes:?}");
}
