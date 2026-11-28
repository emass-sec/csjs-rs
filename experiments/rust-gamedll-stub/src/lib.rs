// SPDX-License-Identifier: GPL-3.0-or-later
//! Throwaway experiment (not a port): can the unmodified Xash3D engine load a
//! Rust cdylib as its game library through the HLSDK-style C ABI, and can every
//! map entity be created through the Xash `SV_CreateEntity` hook instead of one
//! exported symbol per classname?
//!
//! Tables are treated as arrays of pointer-sized slots. Slot indices come from
//! the declaration order in game/engine/engine/eiface.h and physint.h (see
//! docs/interfaces.md). Every stub uses the C calling convention, where the
//! caller cleans the stack, so one "return 0" stub is safe for any argument list
//! whose return type is int-like or void.
#![allow(clippy::missing_safety_doc)]
use core::ffi::{c_char, c_int, c_void};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

const ENGINE_SERVER_PRINT: usize = 81; // enginefuncs_t::pfnServerPrint
const DLL_FUNCTIONS_SLOTS: usize = 50;
const DLL_KEY_VALUE: usize = 6;
const DLL_CLIENT_CONNECT: usize = 15;
const DLL_SERVER_ACTIVATE: usize = 21;
const DLL_GET_GAME_DESCRIPTION: usize = 28;
const INTERFACE_VERSION: c_int = 140;
const SV_PHYSICS_INTERFACE_VERSION: c_int = 6;

static ENGINE: AtomicPtr<*const c_void> = AtomicPtr::new(core::ptr::null_mut());
static CREATED: AtomicU32 = AtomicU32::new(0);

fn server_print(msg: &[u8]) {
    let table = ENGINE.load(Ordering::Relaxed);
    if table.is_null() { return; }
    unsafe {
        let f: extern "C" fn(*const c_char) = core::mem::transmute(*table.add(ENGINE_SERVER_PRINT));
        f(msg.as_ptr().cast());
    }
}

extern "C" fn stub_zero() -> c_int { 0 }
extern "C" fn client_connect() -> c_int { 1 }
extern "C" fn game_description() -> *const c_char { b"rust-gamedll-stub\0".as_ptr().cast() }
extern "C" fn game_init() { server_print(b"[rust] GameInit called from the C engine\n\0"); }
extern "C" fn server_activate(_edicts: *mut c_void, edict_count: c_int, client_max: c_int) {
    let msg = format!(
        "[rust] ServerActivate: edictCount={edict_count} clientMax={client_max} created_via_SV_CreateEntity={}\n\0",
        CREATED.load(Ordering::Relaxed)
    );
    server_print(msg.as_bytes());
}

/// KeyValueData: three `char *` fields, then `int fHandled`. Xash's
/// SV_ParseEdict raises a host error unless the game marks "classname" handled.
#[repr(C)]
pub struct KeyValueData { class: *const c_char, key: *const c_char, value: *const c_char, handled: c_int }
extern "C" fn key_value(_ent: *mut c_void, kvd: *mut KeyValueData) { unsafe { (*kvd).handled = 1; } }

/// physics_interface_t::SV_CreateEntity: 0 = created by the game, -1 = reject.
extern "C" fn sv_create_entity(_ent: *mut c_void, _class: *const c_char) -> c_int {
    CREATED.fetch_add(1, Ordering::Relaxed);
    0
}

#[no_mangle]
pub unsafe extern "C" fn GiveFnptrsToDll(engfuncs: *const *const c_void, _globals: *mut c_void) {
    ENGINE.store(engfuncs as *mut _, Ordering::Relaxed);
    server_print(b"[rust] GiveFnptrsToDll: engine table received\n\0");
}

#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI2(table: *mut *const c_void, version: *mut c_int) -> c_int {
    if *version != INTERFACE_VERSION { *version = INTERFACE_VERSION; return 0; }
    for i in 0..DLL_FUNCTIONS_SLOTS { *table.add(i) = stub_zero as *const c_void; }
    *table.add(0) = game_init as *const c_void;
    *table.add(DLL_KEY_VALUE) = key_value as *const c_void;
    *table.add(DLL_CLIENT_CONNECT) = client_connect as *const c_void;
    *table.add(DLL_SERVER_ACTIVATE) = server_activate as *const c_void;
    *table.add(DLL_GET_GAME_DESCRIPTION) = game_description as *const c_void;
    1
}

#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI(table: *mut *const c_void, version: c_int) -> c_int {
    let mut v = version;
    GetEntityAPI2(table, &mut v)
}

#[no_mangle]
pub unsafe extern "C" fn GetNewDLLFunctions(_table: *mut c_void, _version: *mut c_int) -> c_int { 0 }

/// physics_interface_t layout: `int version;` followed by function pointers.
#[no_mangle]
pub unsafe extern "C" fn Server_GetPhysicsInterface(version: c_int, _api: *mut c_void, iface: *mut *const c_void) -> c_int {
    if version != SV_PHYSICS_INTERFACE_VERSION { return 0; }
    *(iface as *mut c_int) = SV_PHYSICS_INTERFACE_VERSION;
    *iface.add(1) = sv_create_entity as *const c_void;
    server_print(b"[rust] Server_GetPhysicsInterface: SV_CreateEntity installed\n\0");
    1
}
