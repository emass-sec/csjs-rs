// SPDX-License-Identifier: GPL-3.0-or-later
//! csrs-pmove behind the HLSDK game-library ABI, for pm-replay (S2 parity) and later the S1
//! library: `GiveFnptrsToDll`, `GetEntityAPI` (interface version 140) with `pfnPM_Move`,
//! `pfnPM_Init` and `pfnPM_FindTextureType` filled in (slots 34-36 of `DLL_FUNCTIONS`, the
//! order of `engine/eiface.h`), and `rgStuckLast`, which ReGameDLL exports and pm-replay resyncs
//! from each recording before a call. The cvars and player fields are ReGameDLL's defaults
//! (`GameInputs::default()`), which is what every reference recording ran with.
//!
//! One library instance, one movement state, as in the C library. The engine calls in from one
//! thread; the lock only makes the static safe to share.

use core::ffi::{c_char, c_int, c_void, CStr};
use std::sync::Mutex;

use csrs_pmove::abi::PlayerMove;
use csrs_pmove::consts::{CHAR_TEX_CONCRETE, MAX_CLIENTS};
use csrs_pmove::{Callbacks, GameInputs, PmState};

/// `DLL_FUNCTIONS` (HLSDK `engine/eiface.h`): 50 pointers.
const DLL_FUNCTIONS_LEN: usize = 50;
const SLOT_PM_MOVE: usize = 34;
const SLOT_PM_INIT: usize = 35;
const SLOT_PM_FIND_TEXTURE_TYPE: usize = 36;
const INTERFACE_VERSION: c_int = 140;

/// `rgStuckLast[player][server]`, exported under ReGameDLL's name and layout (`int[32][2]`).
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static mut rgStuckLast: [[c_int; 2]; MAX_CLIENTS] = [[0; 2]; MAX_CLIENTS];

static STATE: Mutex<Option<Box<PmState>>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut PmState) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(Box::default);
    // SAFETY: the export is only touched from the engine's thread, inside calls into this library
    // or between them (pm-replay); never concurrently with this copy.
    unsafe {
        st.stuck_last = core::ptr::addr_of!(rgStuckLast).read();
    }
    let r = f(st);
    unsafe {
        core::ptr::addr_of_mut!(rgStuckLast).write(st.stuck_last);
    }
    r
}

/// # Safety
/// `ppmove` is the engine's `playermove_t`, with its callbacks set.
unsafe extern "C" fn pm_init(ppmove: *mut PlayerMove) {
    let pm = &mut *ppmove;
    let mut w = Callbacks::new();
    with_state(|st| csrs_pmove::pm_init(pm, &mut w, st));
}

/// # Safety
/// `ppmove` is the engine's `playermove_t`, with its callbacks and `movevars` set.
unsafe extern "C" fn pm_move(ppmove: *mut PlayerMove, server: c_int) {
    let pm = &mut *ppmove;
    let mv = *pm.movevars;
    let mut w = Callbacks::new();
    let game = GameInputs::default();
    with_state(|st| csrs_pmove::pm_move(pm, &mv, server, &mut w, st, &game));
}

/// # Safety
/// `name` is a NUL-terminated string.
unsafe extern "C" fn pm_find_texture_type(name: *const c_char) -> c_char {
    if name.is_null() {
        return CHAR_TEX_CONCRETE as c_char;
    }
    let name = CStr::from_ptr(name).to_bytes();
    with_state(|st| csrs_pmove::find_texture_type(st, name)) as c_char
}

/// # Safety
/// Called by the engine with its function and globals tables; nothing is kept.
#[no_mangle]
pub unsafe extern "C" fn GiveFnptrsToDll(_funcs: *const c_void, _globals: *mut c_void) {}

/// # Safety
/// `table` points to a `DLL_FUNCTIONS` (50 pointers).
#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI(table: *mut usize, version: c_int) -> c_int {
    if table.is_null() || version != INTERFACE_VERSION {
        return 0;
    }
    let t = core::slice::from_raw_parts_mut(table, DLL_FUNCTIONS_LEN);
    t.fill(0);
    t[SLOT_PM_MOVE] = pm_move as *const () as usize;
    t[SLOT_PM_INIT] = pm_init as *const () as usize;
    t[SLOT_PM_FIND_TEXTURE_TYPE] = pm_find_texture_type as *const () as usize;
    1
}
