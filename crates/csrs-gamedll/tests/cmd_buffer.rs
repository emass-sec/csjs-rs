// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R5 (review M1): the `usercmd_t` given to the game's `CmdStart` is fully initialized. A stand-in library
//! reads all 52 bytes of the buffer, as C may: under Miri (`experiments/miri/run.sh`, both aliasing models, x86-64
//! and i686) a read of an uninitialized byte is an error, so the test fails if any byte, padding included, is not
//! written. Natively it checks the padding bytes are zero and the fields are where C reads them.

use core::cell::Cell;
use core::ffi::CStr;
use core::ptr;
use std::rc::Rc;

use csrs_abi::pm::UserCmd as CUserCmd;
use csrs_abi::tables::{DllFunctions, EngineFuncs, NewDllFunctions};
use csrs_abi::types::{Edict, EntVars, GlobalVars};
use csrs_engine::{Engine, Settings};
use csrs_game::{ClientId, UserCmd};
use csrs_gamedll::{CEdictStore, CGame, ClassFn, Config, GameLibrary};

thread_local! {
    static SEEN: Cell<Option<[u8; 52]>> = const { Cell::new(None) };
}

unsafe extern "C" fn cmd_start(_ed: *const Edict, cmd: *const CUserCmd, _seed: core::ffi::c_uint) {
    // SAFETY: the engine passes a valid `usercmd_t` for the call; every byte is read, as C may read it.
    let b: [u8; 52] = unsafe { ptr::read(cmd.cast::<[u8; 52]>()) };
    SEEN.set(Some(b));
}

unsafe extern "C" fn worldspawn(_pev: *mut EntVars) {}

struct CmdLib;

// SAFETY: no readable spans; nothing reaches the stand-in once its `CGame` is gone.
unsafe impl GameLibrary for CmdLib {
    unsafe fn give_fnptrs(&self, _eng: *mut EngineFuncs, _globals: *mut GlobalVars) -> bool {
        true
    }
    unsafe fn new_dll_functions(&self, _table: *mut NewDllFunctions) -> bool {
        true
    }
    unsafe fn entity_api(&self, table: *mut DllFunctions) -> bool {
        // SAFETY: a writable table.
        unsafe { (*table).pfnCmdStart = Some(cmd_start) };
        true
    }
    fn class(&self, name: &CStr) -> Option<ClassFn> {
        (name.to_bytes() == b"worldspawn").then_some(worldspawn as ClassFn)
    }
    fn readable_spans(&self) -> Vec<(*const u8, usize)> {
        Vec::new()
    }
    fn describe(&self) -> String {
        "cmd-buffer stand-in".into()
    }
}

#[test]
fn every_byte_of_the_cmdstart_buffer_is_written() {
    std::thread::spawn(|| {
        let mut store = CEdictStore::new(16, 1024).unwrap();
        let mut game = CGame::new(Rc::new(CmdLib), &mut store, Config::default()).unwrap();
        let mut e = Engine::new(store, Settings { max_clients: 1, max_edicts: 16, ..Settings::default() }, 1);
        e.set_legacy_hooks(game.legacy_hooks());
        e.init(&mut game);
        let mut b = csrs_bsp::testkit::Builder::minimal();
        b.entities = b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"info_player_start\"\n}\n\0".to_vec();
        e.load_map(&mut game, "cmd", &b.bytes()).unwrap();
        e.connect(&mut game, ClientId(0), "p").unwrap();
        let cmd = UserCmd { lerp_msec: 0x0102, msec: 0x03, lightlevel: 0x1d, buttons: 0x1f1e, impulse: 0x20, weaponselect: 0x21, impact_index: 0x2524_2322, ..UserCmd::default() };
        for _ in 0..3 {
            e.frame_with(&mut game, &[(ClientId(0), cmd, 7)]);
            if SEEN.get().is_some() {
                break;
            }
        }
        let b = SEEN.get().expect("CmdStart ran");
        assert_eq!([b[3], b[29], b[34], b[35]], [0; 4], "padding");
        assert_eq!((&b[0..3], b[28], &b[30..34], &b[36..40]), (&[2u8, 1, 3][..], 0x1d, &[0x1e, 0x1f, 0x20, 0x21][..], &[0x22, 0x23, 0x24, 0x25][..]));
    })
    .join()
    .unwrap();
}
