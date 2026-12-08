// SPDX-License-Identifier: GPL-3.0-or-later
//! `#[repr(C)]` mirrors of the engine <-> game-library structures, as the Xash3D FWGS headers
//! of the reference server declare them: `engine/edict.h`, `engine/progdefs.h`,
//! `engine/eiface.h`, `common/entity_state.h`, `common/weaponinfo.h`, `common/cvardef.h`.
//! Field names follow the C headers. Layouts are asserted in `layout.rs` against clang's record
//! layout dump (i386 and wasm32), see `layout/run.sh`.
//!
//! These mirror Half-Life SDK interface structures, so the Valve SDK terms in `NOTICE` apply.
#![allow(non_snake_case, non_camel_case_types)]

use core::ffi::{c_char, c_int, c_void};

pub use crate::pm::Vec3;

/// `string_t`: an offset from `globalvars_t::pStringBase`.
pub type StringT = c_int;
/// `qboolean`.
pub type Qboolean = c_int;

/// `link_t`: two pointers (engine-private list node).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Link {
    pub prev: *mut Link,
    pub next: *mut Link,
}

/// `entvars_t`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EntVars {
    pub classname: StringT,
    pub globalname: StringT,
    pub origin: Vec3,
    pub oldorigin: Vec3,
    pub velocity: Vec3,
    pub basevelocity: Vec3,
    pub clbasevelocity: Vec3,
    pub movedir: Vec3,
    pub angles: Vec3,
    pub avelocity: Vec3,
    pub punchangle: Vec3,
    pub v_angle: Vec3,
    pub endpos: Vec3,
    pub startpos: Vec3,
    pub impacttime: f32,
    pub starttime: f32,
    pub fixangle: c_int,
    pub idealpitch: f32,
    pub pitch_speed: f32,
    pub ideal_yaw: f32,
    pub yaw_speed: f32,
    pub modelindex: c_int,
    pub model: StringT,
    pub viewmodel: c_int,
    pub weaponmodel: c_int,
    pub absmin: Vec3,
    pub absmax: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub size: Vec3,
    pub ltime: f32,
    pub nextthink: f32,
    pub movetype: c_int,
    pub solid: c_int,
    pub skin: c_int,
    pub body: c_int,
    pub effects: c_int,
    pub gravity: f32,
    pub friction: f32,
    pub light_level: c_int,
    pub sequence: c_int,
    pub gaitsequence: c_int,
    pub frame: f32,
    pub animtime: f32,
    pub framerate: f32,
    pub controller: [u8; 4],
    pub blending: [u8; 2],
    pub scale: f32,
    pub rendermode: c_int,
    pub renderamt: f32,
    pub rendercolor: Vec3,
    pub renderfx: c_int,
    pub health: f32,
    pub frags: f32,
    pub weapons: c_int,
    pub takedamage: f32,
    pub deadflag: c_int,
    pub view_ofs: Vec3,
    pub button: c_int,
    pub impulse: c_int,
    pub chain: *mut Edict,
    pub dmg_inflictor: *mut Edict,
    pub enemy: *mut Edict,
    pub aiment: *mut Edict,
    pub owner: *mut Edict,
    pub groundentity: *mut Edict,
    pub spawnflags: c_int,
    pub flags: c_int,
    pub colormap: c_int,
    pub team: c_int,
    pub max_health: f32,
    pub teleport_time: f32,
    pub armortype: f32,
    pub armorvalue: f32,
    pub waterlevel: c_int,
    pub watertype: c_int,
    pub target: StringT,
    pub targetname: StringT,
    pub netname: StringT,
    pub message: StringT,
    pub dmg_take: f32,
    pub dmg_save: f32,
    pub dmg: f32,
    pub dmgtime: f32,
    pub noise: StringT,
    pub noise1: StringT,
    pub noise2: StringT,
    pub noise3: StringT,
    pub speed: f32,
    pub air_finished: f32,
    pub pain_finished: f32,
    pub radsuit_finished: f32,
    pub pContainingEntity: *mut Edict,
    pub playerclass: c_int,
    pub maxspeed: f32,
    pub fov: f32,
    pub weaponanim: c_int,
    pub pushmsec: c_int,
    pub bInDuck: c_int,
    pub flTimeStepSound: c_int,
    pub flSwimTime: c_int,
    pub flDuckTime: c_int,
    pub iStepLeft: c_int,
    pub flFallVelocity: f32,
    pub gamestate: c_int,
    pub oldbuttons: c_int,
    pub groupinfo: c_int,
    pub iuser1: c_int,
    pub iuser2: c_int,
    pub iuser3: c_int,
    pub iuser4: c_int,
    pub fuser1: f32,
    pub fuser2: f32,
    pub fuser3: f32,
    pub fuser4: f32,
    pub vuser1: Vec3,
    pub vuser2: Vec3,
    pub vuser3: Vec3,
    pub vuser4: Vec3,
    pub euser1: *mut Edict,
    pub euser2: *mut Edict,
    pub euser3: *mut Edict,
    pub euser4: *mut Edict,
}

/// `edict_t` (`struct edict_s`). Xash3D keeps the leaf list as a union of 24 `int` or 48 `short`.
#[repr(C)]
pub struct Edict {
    pub free: Qboolean,
    pub serialnumber: c_int,
    pub area: Link,
    pub headnode: c_int,
    pub num_leafs: c_int,
    pub leafnums: [i16; 48],
    pub freetime: f32,
    pub pvPrivateData: *mut c_void,
    pub v: EntVars,
}

/// `globalvars_t`.
#[repr(C)]
pub struct GlobalVars {
    pub time: f32,
    pub frametime: f32,
    pub force_retouch: f32,
    pub mapname: StringT,
    pub startspot: StringT,
    pub deathmatch: f32,
    pub coop: f32,
    pub teamplay: f32,
    pub serverflags: f32,
    pub found_secrets: f32,
    pub v_forward: Vec3,
    pub v_up: Vec3,
    pub v_right: Vec3,
    pub trace_allsolid: f32,
    pub trace_startsolid: f32,
    pub trace_fraction: f32,
    pub trace_endpos: Vec3,
    pub trace_plane_normal: Vec3,
    pub trace_plane_dist: f32,
    pub trace_ent: *mut Edict,
    pub trace_inopen: f32,
    pub trace_inwater: f32,
    pub trace_hitgroup: c_int,
    pub trace_flags: c_int,
    pub changelevel: c_int,
    pub cdAudioTrack: c_int,
    pub maxClients: c_int,
    pub maxEntities: c_int,
    pub pStringBase: *const c_char,
    pub pSaveData: *mut c_void,
    pub vecLandmarkOffset: Vec3,
}

/// `KeyValueData`, passed to `pfnKeyValue`.
#[repr(C)]
pub struct KeyValueData {
    pub szClassName: *mut c_char,
    pub szKeyName: *mut c_char,
    pub szValue: *mut c_char,
    pub fHandled: c_int,
}

/// `TraceResult`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TraceResult {
    pub fAllSolid: c_int,
    pub fStartSolid: c_int,
    pub fInOpen: c_int,
    pub fInWater: c_int,
    pub flFraction: f32,
    pub vecEndPos: Vec3,
    pub flPlaneDist: f32,
    pub vecPlaneNormal: Vec3,
    pub pHit: *mut Edict,
    pub iHitgroup: c_int,
}

/// `cvar_t` as the game library registers it (`struct cvar_s`, 20 bytes on 32-bit targets).
/// The engine keeps the pointer and writes `string` and `value` when the cvar changes.
#[repr(C)]
pub struct Cvar {
    pub name: *const c_char,
    pub string: *const c_char,
    pub flags: u32,
    pub value: f32,
    pub next: *mut Cvar,
}

/// `color24`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Color24 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// `entity_state_t`: what the engine delta-encodes for every visible entity.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct EntityState {
    pub entityType: c_int,
    pub number: c_int,
    pub msg_time: f32,
    pub messagenum: c_int,
    pub origin: Vec3,
    pub angles: Vec3,
    pub modelindex: c_int,
    pub sequence: c_int,
    pub frame: f32,
    pub colormap: c_int,
    pub skin: i16,
    pub solid: i16,
    pub effects: c_int,
    pub scale: f32,
    pub eflags: u8,
    pub rendermode: c_int,
    pub renderamt: c_int,
    pub rendercolor: Color24,
    pub renderfx: c_int,
    pub movetype: c_int,
    pub animtime: f32,
    pub framerate: f32,
    pub body: c_int,
    pub controller: [u8; 4],
    pub blending: [u8; 4],
    pub velocity: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub aiment: c_int,
    pub owner: c_int,
    pub friction: f32,
    pub gravity: f32,
    pub team: c_int,
    pub playerclass: c_int,
    pub health: c_int,
    pub spectator: Qboolean,
    pub weaponmodel: c_int,
    pub gaitsequence: c_int,
    pub basevelocity: Vec3,
    pub usehull: c_int,
    pub oldbuttons: c_int,
    pub onground: c_int,
    pub iStepLeft: c_int,
    pub flFallVelocity: f32,
    pub fov: f32,
    pub weaponanim: c_int,
    pub startpos: Vec3,
    pub endpos: Vec3,
    pub impacttime: f32,
    pub starttime: f32,
    pub iuser1: c_int,
    pub iuser2: c_int,
    pub iuser3: c_int,
    pub iuser4: c_int,
    pub fuser1: f32,
    pub fuser2: f32,
    pub fuser3: f32,
    pub fuser4: f32,
    pub vuser1: Vec3,
    pub vuser2: Vec3,
    pub vuser3: Vec3,
    pub vuser4: Vec3,
}

/// `clientdata_t`: the owning client's private state (prediction input).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClientData {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub viewmodel: c_int,
    pub punchangle: Vec3,
    pub flags: c_int,
    pub waterlevel: c_int,
    pub watertype: c_int,
    pub view_ofs: Vec3,
    pub health: f32,
    pub bInDuck: c_int,
    pub weapons: c_int,
    pub flTimeStepSound: c_int,
    pub flDuckTime: c_int,
    pub flSwimTime: c_int,
    pub waterjumptime: c_int,
    pub maxspeed: f32,
    pub fov: f32,
    pub weaponanim: c_int,
    pub m_iId: c_int,
    pub ammo_shells: c_int,
    pub ammo_nails: c_int,
    pub ammo_cells: c_int,
    pub ammo_rockets: c_int,
    pub m_flNextAttack: f32,
    pub tfstate: c_int,
    pub pushmsec: c_int,
    pub deadflag: c_int,
    pub physinfo: [c_char; crate::pm::MAX_PHYSINFO_STRING],
    pub iuser1: c_int,
    pub iuser2: c_int,
    pub iuser3: c_int,
    pub iuser4: c_int,
    pub fuser1: f32,
    pub fuser2: f32,
    pub fuser3: f32,
    pub fuser4: f32,
    pub vuser1: Vec3,
    pub vuser2: Vec3,
    pub vuser3: Vec3,
    pub vuser4: Vec3,
}

/// `weapon_data_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WeaponData {
    pub m_iId: c_int,
    pub m_iClip: c_int,
    pub m_flNextPrimaryAttack: f32,
    pub m_flNextSecondaryAttack: f32,
    pub m_flTimeWeaponIdle: f32,
    pub m_fInReload: c_int,
    pub m_fInSpecialReload: c_int,
    pub m_flNextReload: f32,
    pub m_flPumpTime: f32,
    pub m_fReloadTime: f32,
    pub m_fAimedDamage: f32,
    pub m_fNextAimBonus: f32,
    pub m_fInZoom: c_int,
    pub m_iWeaponState: c_int,
    pub iuser1: c_int,
    pub iuser2: c_int,
    pub iuser3: c_int,
    pub iuser4: c_int,
    pub fuser1: f32,
    pub fuser2: f32,
    pub fuser3: f32,
    pub fuser4: f32,
}
