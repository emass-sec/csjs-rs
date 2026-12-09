// SPDX-License-Identifier: GPL-3.0-or-later
//! The function tables of the engine <-> game-library interface, in declaration order:
//! `enginefuncs_t` (159 entries, engine -> game), `DLL_FUNCTIONS` (50, game -> engine,
//! `INTERFACE_VERSION` 140), `NEW_DLL_FUNCTIONS` (5) from `engine/eiface.h`, and Xash3D's
//! `physics_interface_t` (version 6) from `engine/physint.h`.
//!
//! The three HLSDK tables were translated mechanically from the header declarations (one field per
//! declaration, C types mapped to Rust FFI types; draft made by `layout/gen_tables.py`, then edited); `crate::names` holds the same slot names and
//! `layout.rs` asserts every slot's offset. Engine-private types the game library never looks
//! into (`delta_t`, `FILE`, save/restore data, `customization_t`, `netadr_t`) are `c_void`.
//! Function-pointer arguments (`pfnDeltaAddEncoder`, `pfnAddServerCommand`) are typed as an opaque
//! `fn()`; cast to the real signature at the call.
//!
//! Note (verified by reading, 2026-12-08): `pfnCreateBaseline`'s `player_mins`/`player_maxs` are
//! `vec3_t` (`float[3]`), so they arrive as **pointers**: the Xash3D engine passes
//! `host.player_mins[0]` (`engine/server/sv_init.c:503`). ReGameDLL declares them as `Vector` by
//! value (`dlls/client.h:185`, `vec3_t` is `#define`d to `Vector` in `dlls/extdll.h:71`), which
//! does not match this engine's call.
#![allow(non_snake_case)]
// The signatures are the C declarations, one field each; naming them would only hide the mirror.
#![allow(clippy::type_complexity)]

use core::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_ushort, c_void};

use crate::pm::{PlayerMove, UserCmd};
use crate::types::{ClientData, Cvar, Edict, EntVars, EntityState, KeyValueData, TraceResult, WeaponData};

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(non_snake_case)]
pub struct EngineFuncs {
    pub pfnPrecacheModel: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnPrecacheSound: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnSetModel: Option<unsafe extern "C" fn(*mut Edict, *const c_char)>,
    pub pfnModelIndex: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnModelFrames: Option<unsafe extern "C" fn(c_int) -> c_int>,
    pub pfnSetSize: Option<unsafe extern "C" fn(*mut Edict, *const f32, *const f32)>,
    pub pfnChangeLevel: Option<unsafe extern "C" fn(*const c_char, *const c_char)>,
    pub pfnGetSpawnParms: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnSaveSpawnParms: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnVecToYaw: Option<unsafe extern "C" fn(*const f32) -> f32>,
    pub pfnVecToAngles: Option<unsafe extern "C" fn(*const f32, *mut f32)>,
    pub pfnMoveToOrigin: Option<unsafe extern "C" fn(*mut Edict, *const f32, f32, c_int)>,
    pub pfnChangeYaw: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnChangePitch: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnFindEntityByString: Option<unsafe extern "C" fn(*mut Edict, *const c_char, *const c_char) -> *mut Edict>,
    pub pfnGetEntityIllum: Option<unsafe extern "C" fn(*mut Edict) -> c_int>,
    pub pfnFindEntityInSphere: Option<unsafe extern "C" fn(*mut Edict, *const f32, f32) -> *mut Edict>,
    pub pfnFindClientInPVS: Option<unsafe extern "C" fn(*mut Edict) -> *mut Edict>,
    pub pfnEntitiesInPVS: Option<unsafe extern "C" fn(*mut Edict) -> *mut Edict>,
    pub pfnMakeVectors: Option<unsafe extern "C" fn(*const f32)>,
    pub pfnAngleVectors: Option<unsafe extern "C" fn(*const f32, *mut f32, *mut f32, *mut f32)>,
    pub pfnCreateEntity: Option<unsafe extern "C" fn() -> *mut Edict>,
    pub pfnRemoveEntity: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnCreateNamedEntity: Option<unsafe extern "C" fn(c_int) -> *mut Edict>,
    pub pfnMakeStatic: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnEntIsOnFloor: Option<unsafe extern "C" fn(*mut Edict) -> c_int>,
    pub pfnDropToFloor: Option<unsafe extern "C" fn(*mut Edict) -> c_int>,
    pub pfnWalkMove: Option<unsafe extern "C" fn(*mut Edict, f32, f32, c_int) -> c_int>,
    pub pfnSetOrigin: Option<unsafe extern "C" fn(*mut Edict, *const f32)>,
    pub pfnEmitSound: Option<unsafe extern "C" fn(*mut Edict, c_int, *const c_char, f32, f32, c_int, c_int)>,
    pub pfnEmitAmbientSound: Option<unsafe extern "C" fn(*mut Edict, *mut f32, *const c_char, f32, f32, c_int, c_int)>,
    pub pfnTraceLine: Option<unsafe extern "C" fn(*const f32, *const f32, c_int, *mut Edict, *mut TraceResult)>,
    pub pfnTraceToss: Option<unsafe extern "C" fn(*mut Edict, *mut Edict, *mut TraceResult)>,
    pub pfnTraceMonsterHull: Option<unsafe extern "C" fn(*mut Edict, *const f32, *const f32, c_int, *mut Edict, *mut TraceResult) -> c_int>,
    pub pfnTraceHull: Option<unsafe extern "C" fn(*const f32, *const f32, c_int, c_int, *mut Edict, *mut TraceResult)>,
    pub pfnTraceModel: Option<unsafe extern "C" fn(*const f32, *const f32, c_int, *mut Edict, *mut TraceResult)>,
    pub pfnTraceTexture: Option<unsafe extern "C" fn(*mut Edict, *const f32, *const f32) -> *const c_char>,
    pub pfnTraceSphere: Option<unsafe extern "C" fn(*const f32, *const f32, c_int, f32, *mut Edict, *mut TraceResult)>,
    pub pfnGetAimVector: Option<unsafe extern "C" fn(*mut Edict, f32, *mut f32)>,
    pub pfnServerCommand: Option<unsafe extern "C" fn(*const c_char)>,
    pub pfnServerExecute: Option<unsafe extern "C" fn()>,
    pub pfnClientCommand: Option<unsafe extern "C" fn(*mut Edict, *mut c_char, ...)>,
    pub pfnParticleEffect: Option<unsafe extern "C" fn(*const f32, *const f32, f32, f32)>,
    pub pfnLightStyle: Option<unsafe extern "C" fn(c_int, *const c_char)>,
    pub pfnDecalIndex: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnPointContents: Option<unsafe extern "C" fn(*const f32) -> c_int>,
    pub pfnMessageBegin: Option<unsafe extern "C" fn(c_int, c_int, *const f32, *mut Edict)>,
    pub pfnMessageEnd: Option<unsafe extern "C" fn()>,
    pub pfnWriteByte: Option<unsafe extern "C" fn(c_int)>,
    pub pfnWriteChar: Option<unsafe extern "C" fn(c_int)>,
    pub pfnWriteShort: Option<unsafe extern "C" fn(c_int)>,
    pub pfnWriteLong: Option<unsafe extern "C" fn(c_int)>,
    pub pfnWriteAngle: Option<unsafe extern "C" fn(f32)>,
    pub pfnWriteCoord: Option<unsafe extern "C" fn(f32)>,
    pub pfnWriteString: Option<unsafe extern "C" fn(*const c_char)>,
    pub pfnWriteEntity: Option<unsafe extern "C" fn(c_int)>,
    pub pfnCVarRegister: Option<unsafe extern "C" fn(*mut Cvar)>,
    pub pfnCVarGetFloat: Option<unsafe extern "C" fn(*const c_char) -> f32>,
    pub pfnCVarGetString: Option<unsafe extern "C" fn(*const c_char) -> *const c_char>,
    pub pfnCVarSetFloat: Option<unsafe extern "C" fn(*const c_char, f32)>,
    pub pfnCVarSetString: Option<unsafe extern "C" fn(*const c_char, *const c_char)>,
    pub pfnAlertMessage: Option<unsafe extern "C" fn(c_int, *mut c_char, ...)>,
    pub pfnEngineFprintf: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, ...)>,
    pub pfnPvAllocEntPrivateData: Option<unsafe extern "C" fn(*mut Edict, c_long) -> *mut c_void>,
    pub pfnPvEntPrivateData: Option<unsafe extern "C" fn(*mut Edict) -> *mut c_void>,
    pub pfnFreeEntPrivateData: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnSzFromIndex: Option<unsafe extern "C" fn(c_int) -> *const c_char>,
    pub pfnAllocString: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnGetVarsOfEnt: Option<unsafe extern "C" fn(*mut Edict) -> *mut EntVars>,
    pub pfnPEntityOfEntOffset: Option<unsafe extern "C" fn(c_int) -> *mut Edict>,
    pub pfnEntOffsetOfPEntity: Option<unsafe extern "C" fn(*const Edict) -> c_int>,
    pub pfnIndexOfEdict: Option<unsafe extern "C" fn(*const Edict) -> c_int>,
    pub pfnPEntityOfEntIndex: Option<unsafe extern "C" fn(c_int) -> *mut Edict>,
    pub pfnFindEntityByVars: Option<unsafe extern "C" fn(*mut EntVars) -> *mut Edict>,
    pub pfnGetModelPtr: Option<unsafe extern "C" fn(*mut Edict) -> *mut c_void>,
    pub pfnRegUserMsg: Option<unsafe extern "C" fn(*const c_char, c_int) -> c_int>,
    pub pfnAnimationAutomove: Option<unsafe extern "C" fn(*const Edict, f32)>,
    pub pfnGetBonePosition: Option<unsafe extern "C" fn(*const Edict, c_int, *mut f32, *mut f32)>,
    pub pfnFunctionFromName: Option<unsafe extern "C" fn(*const c_char) -> c_ulong>,
    pub pfnNameForFunction: Option<unsafe extern "C" fn(c_ulong) -> *const c_char>,
    pub pfnClientPrintf: Option<unsafe extern "C" fn(*mut Edict, c_int, *const c_char)>,
    pub pfnServerPrint: Option<unsafe extern "C" fn(*const c_char)>,
    pub pfnCmd_Args: Option<unsafe extern "C" fn() -> *const c_char>,
    pub pfnCmd_Argv: Option<unsafe extern "C" fn(c_int) -> *const c_char>,
    pub pfnCmd_Argc: Option<unsafe extern "C" fn() -> c_int>,
    pub pfnGetAttachment: Option<unsafe extern "C" fn(*const Edict, c_int, *mut f32, *mut f32)>,
    pub pfnCRC32_Init: Option<unsafe extern "C" fn(*mut u32)>,
    pub pfnCRC32_ProcessBuffer: Option<unsafe extern "C" fn(*mut u32, *const c_void, c_int)>,
    pub pfnCRC32_ProcessByte: Option<unsafe extern "C" fn(*mut u32, u8)>,
    pub pfnCRC32_Final: Option<unsafe extern "C" fn(u32) -> u32>,
    pub pfnRandomLong: Option<unsafe extern "C" fn(c_int, c_int) -> c_int>,
    pub pfnRandomFloat: Option<unsafe extern "C" fn(f32, f32) -> f32>,
    pub pfnSetView: Option<unsafe extern "C" fn(*const Edict, *const Edict)>,
    pub pfnTime: Option<unsafe extern "C" fn() -> f32>,
    pub pfnCrosshairAngle: Option<unsafe extern "C" fn(*const Edict, f32, f32)>,
    pub pfnLoadFileForMe: Option<unsafe extern "C" fn(*const c_char, *mut c_int) -> *mut u8>,
    pub pfnFreeFile: Option<unsafe extern "C" fn(*mut c_void)>,
    pub pfnEndSection: Option<unsafe extern "C" fn(*const c_char)>,
    pub pfnCompareFileTime: Option<unsafe extern "C" fn(*const c_char, *const c_char, *mut c_int) -> c_int>,
    pub pfnGetGameDir: Option<unsafe extern "C" fn(*mut c_char)>,
    pub pfnCvar_RegisterVariable: Option<unsafe extern "C" fn(*mut Cvar)>,
    pub pfnFadeClientVolume: Option<unsafe extern "C" fn(*const Edict, c_int, c_int, c_int, c_int)>,
    pub pfnSetClientMaxspeed: Option<unsafe extern "C" fn(*const Edict, f32)>,
    pub pfnCreateFakeClient: Option<unsafe extern "C" fn(*const c_char) -> *mut Edict>,
    pub pfnRunPlayerMove: Option<unsafe extern "C" fn(*mut Edict, *const f32, f32, f32, f32, c_ushort, u8, u8)>,
    pub pfnNumberOfEntities: Option<unsafe extern "C" fn() -> c_int>,
    pub pfnGetInfoKeyBuffer: Option<unsafe extern "C" fn(*mut Edict) -> *mut c_char>,
    pub pfnInfoKeyValue: Option<unsafe extern "C" fn(*const c_char, *const c_char) -> *const c_char>,
    pub pfnSetKeyValue: Option<unsafe extern "C" fn(*mut c_char, *mut c_char, *mut c_char)>,
    pub pfnSetClientKeyValue: Option<unsafe extern "C" fn(c_int, *mut c_char, *mut c_char, *mut c_char)>,
    pub pfnIsMapValid: Option<unsafe extern "C" fn(*mut c_char) -> c_int>,
    pub pfnStaticDecal: Option<unsafe extern "C" fn(*const f32, c_int, c_int, c_int)>,
    pub pfnPrecacheGeneric: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnGetPlayerUserId: Option<unsafe extern "C" fn(*mut Edict) -> c_int>,
    pub pfnBuildSoundMsg: Option<unsafe extern "C" fn(*mut Edict, c_int, *const c_char, f32, f32, c_int, c_int, c_int, c_int, *const f32, *mut Edict)>,
    pub pfnIsDedicatedServer: Option<unsafe extern "C" fn() -> c_int>,
    pub pfnCVarGetPointer: Option<unsafe extern "C" fn(*const c_char) -> *mut Cvar>,
    pub pfnGetPlayerWONId: Option<unsafe extern "C" fn(*mut Edict) -> c_uint>,
    pub pfnInfo_RemoveKey: Option<unsafe extern "C" fn(*mut c_char, *const c_char)>,
    pub pfnGetPhysicsKeyValue: Option<unsafe extern "C" fn(*const Edict, *const c_char) -> *const c_char>,
    pub pfnSetPhysicsKeyValue: Option<unsafe extern "C" fn(*const Edict, *const c_char, *const c_char)>,
    pub pfnGetPhysicsInfoString: Option<unsafe extern "C" fn(*const Edict) -> *const c_char>,
    pub pfnPrecacheEvent: Option<unsafe extern "C" fn(c_int, *const c_char) -> c_ushort>,
    pub pfnPlaybackEvent: Option<unsafe extern "C" fn(c_int, *const Edict, c_ushort, f32, *mut f32, *mut f32, f32, f32, c_int, c_int, c_int, c_int)>,
    pub pfnSetFatPVS: Option<unsafe extern "C" fn(*const f32) -> *mut u8>,
    pub pfnSetFatPAS: Option<unsafe extern "C" fn(*const f32) -> *mut u8>,
    pub pfnCheckVisibility: Option<unsafe extern "C" fn(*const Edict, *mut u8) -> c_int>,
    pub pfnDeltaSetField: Option<unsafe extern "C" fn(*mut c_void, *const c_char)>,
    pub pfnDeltaUnsetField: Option<unsafe extern "C" fn(*mut c_void, *const c_char)>,
    pub pfnDeltaAddEncoder: Option<unsafe extern "C" fn(*mut c_char, Option<unsafe extern "C" fn()>)>,
    pub pfnGetCurrentPlayer: Option<unsafe extern "C" fn() -> c_int>,
    pub pfnCanSkipPlayer: Option<unsafe extern "C" fn(*const Edict) -> c_int>,
    pub pfnDeltaFindField: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int>,
    pub pfnDeltaSetFieldByIndex: Option<unsafe extern "C" fn(*mut c_void, c_int)>,
    pub pfnDeltaUnsetFieldByIndex: Option<unsafe extern "C" fn(*mut c_void, c_int)>,
    pub pfnSetGroupMask: Option<unsafe extern "C" fn(c_int, c_int)>,
    pub pfnCreateInstancedBaseline: Option<unsafe extern "C" fn(c_int, *mut EntityState) -> c_int>,
    pub pfnCvar_DirectSet: Option<unsafe extern "C" fn(*mut Cvar, *const c_char)>,
    pub pfnForceUnmodified: Option<unsafe extern "C" fn(c_int, *mut f32, *mut f32, *const c_char)>,
    pub pfnGetPlayerStats: Option<unsafe extern "C" fn(*const Edict, *mut c_int, *mut c_int)>,
    pub pfnAddServerCommand: Option<unsafe extern "C" fn(*const c_char, Option<unsafe extern "C" fn()>)>,
    pub pfnVoice_GetClientListening: Option<unsafe extern "C" fn(c_int, c_int) -> c_int>,
    pub pfnVoice_SetClientListening: Option<unsafe extern "C" fn(c_int, c_int, c_int) -> c_int>,
    pub pfnGetPlayerAuthId: Option<unsafe extern "C" fn(*mut Edict) -> *const c_char>,
    pub pfnSequenceGet: Option<unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void>,
    pub pfnSequencePickSentence: Option<unsafe extern "C" fn(*const c_char, c_int, *mut c_int) -> *mut c_void>,
    pub pfnGetFileSize: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnGetApproxWavePlayLen: Option<unsafe extern "C" fn(*const c_char) -> c_uint>,
    pub pfnIsCareerMatch: Option<unsafe extern "C" fn() -> c_int>,
    pub pfnGetLocalizedStringLength: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub pfnRegisterTutorMessageShown: Option<unsafe extern "C" fn(c_int)>,
    pub pfnGetTimesTutorMessageShown: Option<unsafe extern "C" fn(c_int) -> c_int>,
    pub pfnProcessTutorMessageDecayBuffer: Option<unsafe extern "C" fn(*mut c_int, c_int)>,
    pub pfnConstructTutorMessageDecayBuffer: Option<unsafe extern "C" fn(*mut c_int, c_int)>,
    pub pfnResetTutorMessageDecayData: Option<unsafe extern "C" fn()>,
    pub pfnQueryClientCvarValue: Option<unsafe extern "C" fn(*const Edict, *const c_char)>,
    pub pfnQueryClientCvarValue2: Option<unsafe extern "C" fn(*const Edict, *const c_char, c_int)>,
    pub pfnCheckParm: Option<unsafe extern "C" fn(*mut c_char, *mut *mut c_char) -> c_int>,
    pub pfnPEntityOfEntIndexAllEntities: Option<unsafe extern "C" fn(c_int) -> *mut Edict>,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(non_snake_case)]
pub struct DllFunctions {
    pub pfnGameInit: Option<unsafe extern "C" fn()>,
    pub pfnSpawn: Option<unsafe extern "C" fn(*mut Edict) -> c_int>,
    pub pfnThink: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnUse: Option<unsafe extern "C" fn(*mut Edict, *mut Edict)>,
    pub pfnTouch: Option<unsafe extern "C" fn(*mut Edict, *mut Edict)>,
    pub pfnBlocked: Option<unsafe extern "C" fn(*mut Edict, *mut Edict)>,
    pub pfnKeyValue: Option<unsafe extern "C" fn(*mut Edict, *mut KeyValueData)>,
    pub pfnSave: Option<unsafe extern "C" fn(*mut Edict, *mut c_void)>,
    pub pfnRestore: Option<unsafe extern "C" fn(*mut Edict, *mut c_void, c_int) -> c_int>,
    pub pfnSetAbsBox: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnSaveWriteFields: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, c_int)>,
    pub pfnSaveReadFields: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, c_int)>,
    pub pfnSaveGlobalState: Option<unsafe extern "C" fn(*mut c_void)>,
    pub pfnRestoreGlobalState: Option<unsafe extern "C" fn(*mut c_void)>,
    pub pfnResetGlobalState: Option<unsafe extern "C" fn()>,
    pub pfnClientConnect: Option<unsafe extern "C" fn(*mut Edict, *const c_char, *const c_char, *mut c_char) -> c_int>,
    pub pfnClientDisconnect: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnClientKill: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnClientPutInServer: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnClientCommand: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnClientUserInfoChanged: Option<unsafe extern "C" fn(*mut Edict, *mut c_char)>,
    pub pfnServerActivate: Option<unsafe extern "C" fn(*mut Edict, c_int, c_int)>,
    pub pfnServerDeactivate: Option<unsafe extern "C" fn()>,
    pub pfnPlayerPreThink: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnPlayerPostThink: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnStartFrame: Option<unsafe extern "C" fn()>,
    pub pfnParmsNewLevel: Option<unsafe extern "C" fn()>,
    pub pfnParmsChangeLevel: Option<unsafe extern "C" fn()>,
    pub pfnGetGameDescription: Option<unsafe extern "C" fn() -> *const c_char>,
    pub pfnPlayerCustomization: Option<unsafe extern "C" fn(*mut Edict, *mut c_void)>,
    pub pfnSpectatorConnect: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnSpectatorDisconnect: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnSpectatorThink: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnSys_Error: Option<unsafe extern "C" fn(*const c_char)>,
    pub pfnPM_Move: Option<unsafe extern "C" fn(*mut PlayerMove, c_int)>,
    pub pfnPM_Init: Option<unsafe extern "C" fn(*mut PlayerMove)>,
    pub pfnPM_FindTextureType: Option<unsafe extern "C" fn(*mut c_char) -> c_char>,
    pub pfnSetupVisibility: Option<unsafe extern "C" fn(*mut Edict, *mut Edict, *mut *mut u8, *mut *mut u8)>,
    pub pfnUpdateClientData: Option<unsafe extern "C" fn(*const Edict, c_int, *mut ClientData)>,
    pub pfnAddToFullPack: Option<unsafe extern "C" fn(*mut EntityState, c_int, *mut Edict, *mut Edict, c_int, c_int, *mut u8) -> c_int>,
    pub pfnCreateBaseline: Option<unsafe extern "C" fn(c_int, c_int, *mut EntityState, *mut Edict, c_int, *mut f32, *mut f32)>,
    pub pfnRegisterEncoders: Option<unsafe extern "C" fn()>,
    pub pfnGetWeaponData: Option<unsafe extern "C" fn(*mut Edict, *mut WeaponData) -> c_int>,
    pub pfnCmdStart: Option<unsafe extern "C" fn(*const Edict, *const UserCmd, c_uint)>,
    pub pfnCmdEnd: Option<unsafe extern "C" fn(*const Edict)>,
    pub pfnConnectionlessPacket: Option<unsafe extern "C" fn(*const c_void, *const c_char, *mut c_char, *mut c_int) -> c_int>,
    pub pfnGetHullBounds: Option<unsafe extern "C" fn(c_int, *mut f32, *mut f32) -> c_int>,
    pub pfnCreateInstancedBaselines: Option<unsafe extern "C" fn()>,
    pub pfnInconsistentFile: Option<unsafe extern "C" fn(*const Edict, *const c_char, *mut c_char) -> c_int>,
    pub pfnAllowLagCompensation: Option<unsafe extern "C" fn() -> c_int>,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(non_snake_case)]
pub struct NewDllFunctions {
    pub pfnOnFreeEntPrivateData: Option<unsafe extern "C" fn(*mut Edict)>,
    pub pfnGameShutdown: Option<unsafe extern "C" fn()>,
    pub pfnShouldCollide: Option<unsafe extern "C" fn(*mut Edict, *mut Edict) -> c_int>,
    pub pfnCvarValue: Option<unsafe extern "C" fn(*const Edict, *const c_char)>,
    pub pfnCvarValue2: Option<unsafe extern "C" fn(*const Edict, c_int, *const c_char, *const c_char)>,
}

/// `physics_interface_t` (Xash3D extension, `SV_PHYSICS_INTERFACE_VERSION` 6): an `int` version
/// and 24 function pointers. Only `SV_CreateEntity` is typed; the rest stay null in a game
/// library that does not provide them.
#[repr(C)]
pub struct PhysicsInterface {
    pub version: c_int,
    /// Returns 0 when the game created the entity, -1 to reject it.
    pub SV_CreateEntity: Option<unsafe extern "C" fn(*mut Edict, *const c_char) -> c_int>,
    pub rest: [Option<unsafe extern "C" fn()>; 23],
}

pub const INTERFACE_VERSION: c_int = 140;
pub const NEW_DLL_FUNCTIONS_VERSION: c_int = 1;
pub const SV_PHYSICS_INTERFACE_VERSION: c_int = 6;
