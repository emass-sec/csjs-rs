// SPDX-License-Identifier: GPL-3.0-or-later
//! Interface constants the S1 game library uses, with the values of the Xash3D headers
//! (`common/const.h`, `common/cvardef.h`, `common/entity_state.h`, `engine/eiface.h`).
//! Values only; `layout/run.sh` re-checks each one against the headers with the C compiler.

use core::ffi::c_int;

// entvars_t::flags
pub const FL_CLIENT: c_int = 1 << 3;
pub const FL_GODMODE: c_int = 1 << 6;
pub const FL_NOTARGET: c_int = 1 << 7;
pub const FL_SKIPLOCALHOST: c_int = 1 << 8;
pub const FL_ONGROUND: c_int = 1 << 9;
pub const FL_FAKECLIENT: c_int = 1 << 13;
pub const FL_DUCKING: c_int = 1 << 14;
pub const FL_PROXY: c_int = 1 << 20;
pub const FL_SPECTATOR: c_int = 1 << 26;
pub const FL_CUSTOMENTITY: c_int = 1 << 29;
pub const FL_KILLME: c_int = 1 << 30;

// entvars_t::movetype
pub const MOVETYPE_NONE: c_int = 0;
pub const MOVETYPE_WALK: c_int = 3;
pub const MOVETYPE_FLY: c_int = 5;
pub const MOVETYPE_TOSS: c_int = 6;
pub const MOVETYPE_PUSH: c_int = 7;
pub const MOVETYPE_NOCLIP: c_int = 8;

// entvars_t::solid
pub const SOLID_NOT: c_int = 0;
pub const SOLID_TRIGGER: c_int = 1;
pub const SOLID_BBOX: c_int = 2;
pub const SOLID_SLIDEBOX: c_int = 3;
pub const SOLID_BSP: c_int = 4;

pub const DEAD_NO: c_int = 0;
pub const DAMAGE_AIM: f32 = 2.0;

// entvars_t::effects
pub const EF_NOINTERP: c_int = 32;
pub const EF_NODRAW: c_int = 128;

// entity_state_t
pub const ENTITY_NORMAL: c_int = 1;
pub const ENTITY_BEAM: c_int = 2;
pub const EFLAG_SLERP: u8 = 1;

// pfnMessageBegin destinations
pub const MSG_BROADCAST: c_int = 0;
pub const MSG_ONE: c_int = 1;
pub const MSG_ALL: c_int = 2;
pub const MSG_INIT: c_int = 3;
pub const MSG_PVS: c_int = 4;
pub const MSG_ONE_UNRELIABLE: c_int = 8;

// cvar_t::flags
pub const FCVAR_ARCHIVE: u32 = 1 << 0;
pub const FCVAR_SERVER: u32 = 1 << 2;
pub const FCVAR_EXTDLL: u32 = 1 << 3;
pub const FCVAR_PROTECTED: u32 = 1 << 5;

// ALERT_TYPE (pfnAlertMessage)
pub const AT_NOTICE: c_int = 0;
pub const AT_CONSOLE: c_int = 1;
pub const AT_AICONSOLE: c_int = 2;
pub const AT_WARNING: c_int = 3;
pub const AT_ERROR: c_int = 4;
pub const AT_LOGGED: c_int = 5;

/// Highest client count of the protocol (`MAX_CLIENTS`, `common/xash3d_types.h`).
pub const MAX_CLIENTS: usize = 32;
