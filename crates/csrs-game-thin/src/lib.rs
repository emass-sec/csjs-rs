// SPDX-License-Identifier: GPL-3.0-or-later
//! csjs-rs S1 thin game library: a Counter-Strike server game library (`cs_server.so` in the
//! engine's terms) written in Rust, loaded by the unmodified Xash3D engine through the HLSDK C ABI.
//!
//! Scope (BUILD-PLAN S1, D17): joining, spawning, walking, jumping, ducking and the basic HUD.
//! Movement is `csrs-pmove` (S2). No weapons, economy, rounds or game rules.
//!
//! Layout of the unsafe code:
//! - this file: the exports the engine looks up, and one `extern "C"` function per table slot;
//!   each converts raw pointers into checked values and runs the body inside [`guard`];
//! - `engine.rs`: every call into the engine and every access to engine memory.
//!
//! The other modules are safe Rust.
//!
//! **Panics.** Unwinding across `extern "C"` is undefined in older Rust and an abort in newer
//! Rust, so every entry point catches panics (`catch_unwind`), reports them once through the
//! engine's console, and returns a neutral value. The game state lock is a `try_lock`: a
//! re-entrant call (the engine calling back into the library while it is inside the engine) gets
//! the neutral value instead of a deadlock.

#![allow(clippy::missing_safety_doc)]

pub mod engine;
pub mod game;
pub mod movement;
pub mod msg;
pub mod net;

use core::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use csrs_abi::pm::{PlayerMove, UserCmd};
use csrs_abi::tables::{INTERFACE_VERSION, SV_PHYSICS_INTERFACE_VERSION};
use csrs_abi::consts::FL_DUCKING;
use csrs_abi::{ClientData, DllFunctions, Edict, EngineFuncs, EntityState, GlobalVars, KeyValueData, PhysicsInterface, WeaponData};

use engine::{engine, cstr_bytes, EdictPtr, Engine};
use game::Game;

static GAME: Mutex<Option<Game>> = Mutex::new(None);
static PANICKED: AtomicBool = AtomicBool::new(false);

/// Runs `f` with the engine and the game state, catching panics. Returns `default` when the
/// engine is not installed, the state is busy (re-entrant call) or `f` panicked.
fn guard<R>(name: &str, default: R, f: impl FnOnce(&Engine, &mut Game) -> R) -> R {
    let Some(e) = engine() else { return default };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut lock = match GAME.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        let g = lock.get_or_insert_with(Game::default);
        Some(f(e, g))
    }));
    match result {
        Ok(Some(r)) => r,
        Ok(None) => default,
        Err(p) => {
            if !PANICKED.swap(true, Ordering::Relaxed) {
                let msg = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                e.error(&format!("csjs-rs: panic in {name}: {msg} (further panics not reported)\n"));
            }
            default
        }
    }
}

/// As [`guard`], for an entry point that takes an edict: a null or out-of-range edict skips the
/// body.
fn guard_edict<R>(name: &str, default: R, p: *const Edict, f: impl FnOnce(&Engine, &mut Game, EdictPtr) -> R) -> R {
    guard(name, None, |e, g| e.edict(p).map(|ent| f(e, g, ent))).unwrap_or(default)
}

// ---- exports the engine looks up by name ------------------------------------------------------

/// # Safety
/// Called once by the engine with its function table and globals, both valid for the process.
#[no_mangle]
pub unsafe extern "C" fn GiveFnptrsToDll(funcs: *const EngineFuncs, globals: *mut GlobalVars) {
    let _ = catch_unwind(|| engine::install(funcs, globals));
}

fn dll_functions() -> DllFunctions {
    DllFunctions {
        pfnGameInit: Some(game_init),
        pfnSpawn: Some(spawn),
        pfnThink: Some(noop_edict),
        pfnUse: Some(noop_edict2),
        pfnTouch: Some(noop_edict2),
        pfnBlocked: Some(noop_edict2),
        pfnKeyValue: Some(key_value),
        pfnSave: Some(save),
        pfnRestore: Some(restore),
        pfnSetAbsBox: Some(set_abs_box),
        pfnSaveWriteFields: Some(save_fields),
        pfnSaveReadFields: Some(save_fields),
        pfnSaveGlobalState: Some(noop_ptr),
        pfnRestoreGlobalState: Some(noop_ptr),
        pfnResetGlobalState: Some(noop),
        pfnClientConnect: Some(client_connect),
        pfnClientDisconnect: Some(client_disconnect),
        pfnClientKill: Some(noop_edict),
        pfnClientPutInServer: Some(client_put_in_server),
        pfnClientCommand: Some(noop_edict),
        pfnClientUserInfoChanged: Some(client_userinfo_changed),
        pfnServerActivate: Some(server_activate),
        pfnServerDeactivate: Some(server_deactivate),
        pfnPlayerPreThink: Some(player_pre_think),
        pfnPlayerPostThink: Some(noop_edict),
        pfnStartFrame: Some(start_frame),
        pfnParmsNewLevel: Some(noop),
        pfnParmsChangeLevel: Some(noop),
        pfnGetGameDescription: Some(get_game_description),
        pfnPlayerCustomization: Some(player_customization),
        pfnSpectatorConnect: Some(noop_edict),
        pfnSpectatorDisconnect: Some(noop_edict),
        pfnSpectatorThink: Some(noop_edict),
        pfnSys_Error: Some(sys_error),
        pfnPM_Move: Some(pm_move),
        pfnPM_Init: Some(pm_init),
        pfnPM_FindTextureType: Some(pm_find_texture_type),
        pfnSetupVisibility: Some(setup_visibility),
        pfnUpdateClientData: Some(update_client_data),
        pfnAddToFullPack: Some(add_to_full_pack),
        pfnCreateBaseline: Some(create_baseline),
        // No custom delta encoders: S1 tests whether the client works without them (D17).
        pfnRegisterEncoders: Some(noop),
        pfnGetWeaponData: Some(get_weapon_data),
        pfnCmdStart: Some(cmd_start),
        pfnCmdEnd: Some(cmd_end),
        pfnConnectionlessPacket: Some(connectionless_packet),
        pfnGetHullBounds: Some(get_hull_bounds),
        pfnCreateInstancedBaselines: Some(noop),
        pfnInconsistentFile: Some(inconsistent_file),
        pfnAllowLagCompensation: Some(allow_lag_compensation),
    }
}

/// # Safety
/// `table` points to a `DLL_FUNCTIONS` (50 pointers).
#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI(table: *mut DllFunctions, version: c_int) -> c_int {
    if table.is_null() || version != INTERFACE_VERSION {
        return 0;
    }
    table.write(dll_functions());
    1
}

/// # Safety
/// `table` points to a `DLL_FUNCTIONS`, `version` to an `int`.
#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI2(table: *mut DllFunctions, version: *mut c_int) -> c_int {
    if table.is_null() || version.is_null() {
        return 0;
    }
    if *version != INTERFACE_VERSION {
        *version = INTERFACE_VERSION;
        return 0;
    }
    table.write(dll_functions());
    1
}

/// Xash3D's extension interface. Only `SV_CreateEntity` is provided: it accepts every class
/// name, so the engine never looks up per-class exports (this library has none) and passes all
/// map entities to `KeyValue` and `Spawn`, which decide what to keep.
///
/// # Safety
/// `iface` points to the engine's `physics_interface_t`.
#[no_mangle]
pub unsafe extern "C" fn Server_GetPhysicsInterface(version: c_int, _api: *mut c_void, iface: *mut PhysicsInterface) -> c_int {
    if iface.is_null() || version != SV_PHYSICS_INTERFACE_VERSION {
        return 0;
    }
    iface.write(PhysicsInterface { version: SV_PHYSICS_INTERFACE_VERSION, SV_CreateEntity: Some(create_entity), rest: [None; 23] });
    1
}

// ---- table entries ------------------------------------------------------------------------------

unsafe extern "C" fn noop() {}
unsafe extern "C" fn noop_ptr(_: *mut c_void) {}
unsafe extern "C" fn noop_edict(_: *mut Edict) {}
unsafe extern "C" fn noop_edict2(_: *mut Edict, _: *mut Edict) {}
unsafe extern "C" fn save(_: *mut Edict, _: *mut c_void) {}
unsafe extern "C" fn restore(_: *mut Edict, _: *mut c_void, _: c_int) -> c_int {
    0
}
unsafe extern "C" fn save_fields(_: *mut c_void, _: *const c_char, _: *mut c_void, _: *mut c_void, _: c_int) {}
unsafe extern "C" fn player_customization(_: *mut Edict, _: *mut c_void) {}

unsafe extern "C" fn create_entity(ent: *mut Edict, _classname: *const c_char) -> c_int {
    guard_edict("SV_CreateEntity", -1, ent, |e, _, ent| {
        e.alloc_private_data(ent);
        0
    })
}

unsafe extern "C" fn game_init() {
    guard("GameInit", (), |e, g| g.game_init(e))
}

unsafe extern "C" fn spawn(ent: *mut Edict) -> c_int {
    guard_edict("Spawn", -1, ent, |e, g, ent| g.spawn(e, ent))
}

unsafe extern "C" fn key_value(ent: *mut Edict, kvd: *mut KeyValueData) {
    let Some(kvd) = kvd.as_mut() else { return };
    // Copied before the guard: the engine's strings stay valid for the call.
    let (class, key, value) = (cstr_bytes(kvd.szClassName), cstr_bytes(kvd.szKeyName), cstr_bytes(kvd.szValue));
    let handled = guard_edict("KeyValue", false, ent, |e, g, ent| g.key_value(e, ent, &class, &key, &value));
    if handled {
        kvd.fHandled = 1;
    }
}

/// `SetAbsBox`: the engine's default box (bounds plus a 1-unit margin), as ReGameDLL's base
/// entity computes for non-rotated entities.
unsafe extern "C" fn set_abs_box(ent: *mut Edict) {
    guard_edict("SetAbsBox", (), ent, |_, _, ent| {
        ent.write(|v| {
            for i in 0..3 {
                v.absmin[i] = v.origin[i] + v.mins[i] - 1.0;
                v.absmax[i] = v.origin[i] + v.maxs[i] + 1.0;
            }
        })
    })
}

unsafe extern "C" fn client_connect(ent: *mut Edict, _name: *const c_char, _addr: *const c_char, _reject: *mut c_char) -> c_int {
    guard_edict("ClientConnect", 0, ent, |_, g, ent| g.client_connect(ent) as c_int)
}

unsafe extern "C" fn client_disconnect(ent: *mut Edict) {
    guard_edict("ClientDisconnect", (), ent, |_, g, ent| g.client_disconnect(ent))
}

unsafe extern "C" fn client_put_in_server(ent: *mut Edict) {
    guard_edict("ClientPutInServer", (), ent, |e, g, ent| {
        e.alloc_private_data(ent);
        g.client_put_in_server(e, ent)
    })
}

unsafe extern "C" fn client_userinfo_changed(_ent: *mut Edict, _info: *mut c_char) {}

unsafe extern "C" fn server_activate(_list: *mut Edict, edict_count: c_int, max_clients: c_int) {
    guard("ServerActivate", (), |e, g| g.server_activate(e, edict_count, max_clients))
}

unsafe extern "C" fn server_deactivate() {
    guard("ServerDeactivate", (), |_, g| g.server_deactivate())
}

unsafe extern "C" fn player_pre_think(ent: *mut Edict) {
    guard_edict("PlayerPreThink", (), ent, |e, g, ent| g.player_pre_think(e, ent))
}

unsafe extern "C" fn start_frame() {
    // Locked movement cvars and unsupported settings, checked before the next player commands run.
    guard("StartFrame", (), |e, g| g.start_frame(e))
}

unsafe extern "C" fn get_game_description() -> *const c_char {
    c"Counter-Strike".as_ptr()
}

unsafe extern "C" fn sys_error(msg: *const c_char) {
    let text = engine::cstr_string(msg);
    let _ = catch_unwind(|| {
        if let Some(e) = engine() {
            e.server_print(&format!("csjs-rs: engine Sys_Error: {text}\n"));
        }
    });
}

unsafe extern "C" fn pm_init(ppmove: *mut PlayerMove) {
    let Some(pm) = ppmove.as_mut() else { return };
    guard("PM_Init", (), |_, _| {
        // SAFETY: the engine fills every callback of its playermove_t before PM_Init.
        let mut w = unsafe { csrs_pmove::Callbacks::new() };
        movement::with_state(|st| csrs_pmove::pm_init(pm, &mut w, st));
    })
}

unsafe extern "C" fn pm_move(ppmove: *mut PlayerMove, server: c_int) {
    let Some(pm) = ppmove.as_mut() else { return };
    guard("PM_Move", (), |e, g| {
        if let Err(kind) = movement::validate(pm) {
            movement::report_once(kind, |s| e.error(s));
            return;
        }
        // SAFETY: validated non-null; the engine's movevars for this frame.
        let mv = unsafe { *pm.movevars };
        let inputs = movement::inputs(g.cvars.as_ref());
        // SAFETY: the engine fills every callback of its playermove_t before PM_Move.
        let mut w = unsafe { csrs_pmove::Callbacks::new() };
        movement::with_state(|st| csrs_pmove::pm_move(pm, &mv, server, &mut w, st, &inputs));
    })
}

unsafe extern "C" fn pm_find_texture_type(name: *mut c_char) -> c_char {
    const CHAR_TEX_CONCRETE: c_char = b'C' as c_char;
    if name.is_null() {
        return CHAR_TEX_CONCRETE;
    }
    let name = cstr_bytes(name);
    guard("PM_FindTextureType", CHAR_TEX_CONCRETE, |_, _| {
        movement::with_state(|st| csrs_pmove::find_texture_type(st, &name) as c_char).unwrap_or(CHAR_TEX_CONCRETE)
    })
}

unsafe extern "C" fn setup_visibility(view: *mut Edict, client: *mut Edict, pvs: *mut *mut u8, pas: *mut *mut u8) {
    if pvs.is_null() || pas.is_null() {
        return;
    }
    let sets = guard_edict("SetupVisibility", None, client, |e, _, client| {
        let target = e.edict(view).unwrap_or(client);
        if client.read(|v| v.flags & csrs_abi::consts::FL_PROXY != 0) {
            // SAFETY: null is "no set".
            let none = unsafe { engine::VisSet::from_engine(core::ptr::null_mut()) };
            return Some((none, none));
        }
        let org = target.read(net::view_origin);
        Some((e.set_fat_pvs(org), e.set_fat_pas(org)))
    });
    if let Some((v, a)) = sets {
        *pvs = v.raw();
        *pas = a.raw();
    }
}

unsafe extern "C" fn update_client_data(ent: *const Edict, _sendweapons: c_int, cd: *mut ClientData) {
    let Some(cd) = cd.as_mut() else { return };
    guard_edict("UpdateClientData", (), ent, |e, g, ent| {
        if !g.in_game(ent.index()) {
            return;
        }
        ent.read(|v| net::update_client_data(cd, v, 0));
        e.physinfo(ent, &mut cd.physinfo);
    })
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn add_to_full_pack(
    state: *mut EntityState,
    eindex: c_int,
    ent: *mut Edict,
    host: *mut Edict,
    hostflags: c_int,
    player: c_int,
    set: *mut u8,
) -> c_int {
    let Some(state) = state.as_mut() else { return 0 };
    // SAFETY: the engine's set for this frame (or null).
    let set = engine::VisSet::from_engine(set);
    guard("AddToFullPack", 0, |e, _| {
        let (Some(ent), Some(host)) = (e.edict(ent), e.edict(host)) else { return 0 };
        let is_host = ent == host;
        let (model, aiment, owner) = ent.read(|v| (v.model, v.aiment, v.owner));
        let aiment = if aiment.is_null() { 0 } else { e.edict(aiment).map_or(0, |a| a.index()) };
        let owner_ptr = owner;
        let owner = if owner_ptr.is_null() { 0 } else { e.edict(owner_ptr).map_or(0, |o| o.index()) };
        let inputs = net::PackInputs {
            e: eindex,
            is_host,
            player: player != 0,
            hostflags,
            has_model: !e.string(model).is_empty(),
            visible: is_host || e.check_visibility(ent, set),
            aiment,
            owner,
            owner_is_host: owner_ptr == host.raw(),
            // No weapons in S1, so no third-person weapon model.
            weaponmodel_index: 0,
            max_clients: e.max_clients(),
        };
        ent.read(|v| net::add_to_full_pack(state, v, &inputs)) as c_int
    })
}

unsafe extern "C" fn create_baseline(
    player: c_int,
    eindex: c_int,
    baseline: *mut EntityState,
    ent: *mut Edict,
    playermodelindex: c_int,
    player_mins: *mut f32,
    player_maxs: *mut f32,
) {
    // Xash3D passes the two hull vectors by pointer (`sv_init.c:503`).
    let Some(b) = baseline.as_mut() else { return };
    let read3 = |p: *mut f32| if p.is_null() { [0.0; 3] } else { [*p, *p.add(1), *p.add(2)] };
    let hull = (read3(player_mins), read3(player_maxs));
    guard_edict("CreateBaseline", (), ent, |_, _, ent| {
        ent.read(|v| net::create_baseline(player != 0, eindex, b, v, playermodelindex, hull))
    })
}

unsafe extern "C" fn get_weapon_data(_ent: *mut Edict, _info: *mut WeaponData) -> c_int {
    0
}

unsafe extern "C" fn cmd_start(ent: *const Edict, _cmd: *const UserCmd, seed: c_uint) {
    guard_edict("CmdStart", (), ent, |_, g, ent| g.cmd_start(ent, seed))
}

unsafe extern "C" fn cmd_end(ent: *const Edict) {
    guard_edict("CmdEnd", (), ent, |e, g, ent| {
        if g.in_game(ent.index()) && ent.read(|v| v.flags & FL_DUCKING != 0) {
            e.set_size(ent, net::VEC_DUCK_HULL_MIN, net::VEC_DUCK_HULL_MAX);
        }
    })
}

unsafe extern "C" fn connectionless_packet(_from: *const c_void, _args: *const c_char, _out: *mut c_char, len: *mut c_int) -> c_int {
    if let Some(len) = len.as_mut() {
        *len = 0;
    }
    0
}

unsafe extern "C" fn get_hull_bounds(hull: c_int, mins: *mut f32, maxs: *mut f32) -> c_int {
    if mins.is_null() || maxs.is_null() {
        return 0;
    }
    match net::hull_bounds(hull) {
        Some((lo, hi)) => {
            core::ptr::copy_nonoverlapping(lo.as_ptr(), mins, 3);
            core::ptr::copy_nonoverlapping(hi.as_ptr(), maxs, 3);
            1
        }
        None => 0,
    }
}

unsafe extern "C" fn inconsistent_file(_ent: *const Edict, _name: *const c_char, _disconnect: *mut c_char) -> c_int {
    0
}

unsafe extern "C" fn allow_lag_compensation() -> c_int {
    1
}

/// The game description, for tests and tools.
pub fn description() -> &'static CStr {
    c"Counter-Strike"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_complete() {
        // Every slot is filled: a null slot would be a null call in an engine that does not check.
        let t = dll_functions();
        let n = core::mem::size_of::<DllFunctions>() / core::mem::size_of::<usize>();
        assert_eq!(n, 50);
        // SAFETY: DllFunctions is 50 pointer-sized Option<fn> fields; reading them as usize is
        // only used to check for null.
        let words: [usize; 50] = unsafe { core::mem::transmute(t) };
        assert!(words.iter().all(|&w| w != 0));
    }

    #[test]
    fn api2_negotiates_version() {
        let mut t = core::mem::MaybeUninit::<DllFunctions>::zeroed();
        let mut v = 139;
        // SAFETY: valid pointers.
        assert_eq!(unsafe { GetEntityAPI2(t.as_mut_ptr(), &mut v) }, 0);
        assert_eq!(v, 140);
        assert_eq!(unsafe { GetEntityAPI2(t.as_mut_ptr(), &mut v) }, 1);
        assert_eq!(unsafe { GetEntityAPI(t.as_mut_ptr(), 139) }, 0);
    }

    #[test]
    fn hull_bounds_export() {
        let (mut lo, mut hi) = ([9.0f32; 3], [9.0f32; 3]);
        // SAFETY: valid 3-float arrays.
        assert_eq!(unsafe { get_hull_bounds(1, lo.as_mut_ptr(), hi.as_mut_ptr()) }, 1);
        assert_eq!((lo, hi), (net::VEC_DUCK_HULL_MIN, net::VEC_DUCK_HULL_MAX));
        assert_eq!(unsafe { get_hull_bounds(7, lo.as_mut_ptr(), hi.as_mut_ptr()) }, 0);
        assert_eq!(unsafe { get_hull_bounds(0, core::ptr::null_mut(), hi.as_mut_ptr()) }, 0);
    }

    #[test]
    fn entry_points_without_engine_are_inert() {
        // Before GiveFnptrsToDll every entry point returns its neutral value.
        // SAFETY: null pointers are accepted by every entry point.
        unsafe {
            assert_eq!(spawn(core::ptr::null_mut()), -1);
            assert_eq!(create_entity(core::ptr::null_mut(), core::ptr::null()), -1);
            pm_move(core::ptr::null_mut(), 1);
            key_value(core::ptr::null_mut(), core::ptr::null_mut());
            assert_eq!(add_to_full_pack(core::ptr::null_mut(), 1, core::ptr::null_mut(), core::ptr::null_mut(), 0, 0, core::ptr::null_mut()), 0);
            assert_eq!(pm_find_texture_type(core::ptr::null_mut()), b'C' as c_char);
        }
    }
}
