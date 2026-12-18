// SPDX-License-Identifier: GPL-3.0-or-later
//! Constants of the movement code, with their C types (ReGameDLL `common/const.h`,
//! `common/in_buttons.h`, `engine/bspfile.h`, `dlls/cdll_dll.h`, `pm_shared/pm_shared.h`,
//! `pm_shared/pm_materials.h`, `game_shared/bot/nav.h`). `double` constants stay `f64`: the C code
//! promotes the expressions that use them.
#![allow(dead_code)]

use core::ffi::c_int;

pub const MAX_CLIENTS: usize = 32;

pub const FL_ONGROUND: c_int = 1 << 9;
pub const FL_WATERJUMP: c_int = 1 << 11;
pub const FL_FROZEN: c_int = 1 << 12;
pub const FL_DUCKING: c_int = 1 << 14;
pub const FL_ONTRAIN: c_int = 1 << 24;

pub const IN_ATTACK: c_int = 1 << 0;
pub const IN_JUMP: c_int = 1 << 1;
pub const IN_DUCK: c_int = 1 << 2;
pub const IN_FORWARD: c_int = 1 << 3;
pub const IN_BACK: c_int = 1 << 4;
pub const IN_MOVELEFT: c_int = 1 << 9;
pub const IN_MOVERIGHT: c_int = 1 << 10;
pub const IN_RUN: c_int = 1 << 12;

pub const MOVETYPE_NONE: c_int = 0;
pub const MOVETYPE_WALK: c_int = 3;
pub const MOVETYPE_FLY: c_int = 5;
pub const MOVETYPE_TOSS: c_int = 6;
pub const MOVETYPE_NOCLIP: c_int = 8;
pub const MOVETYPE_FLYMISSILE: c_int = 9;
pub const MOVETYPE_BOUNCE: c_int = 10;
pub const MOVETYPE_BOUNCEMISSILE: c_int = 11;

pub const DEAD_NO: c_int = 0;
pub const DEAD_DEAD: c_int = 2;

pub const CONTENTS_EMPTY: c_int = -1;
pub const CONTENTS_SOLID: c_int = -2;
pub const CONTENTS_WATER: c_int = -3;
pub const CONTENTS_SLIME: c_int = -4;
pub const CONTENTS_CURRENT_0: c_int = -9;
pub const CONTENTS_CURRENT_DOWN: c_int = -14;
pub const CONTENTS_TRANSLUCENT: c_int = -15;
pub const CONTENTS_LADDER: c_int = -16;

pub const PLAYER_PREVENT_DUCK: c_int = 1 << 4;
pub const PLAYER_PREVENT_CLIMB: c_int = 1 << 5;
pub const PLAYER_PREVENT_JUMP: c_int = 1 << 6;
pub const PLAYER_PREVENT_DDUCK: c_int = 1 << 7;

pub const OBS_ROAMING: c_int = 3;

pub const PM_NORMAL: c_int = 0;
pub const MOD_BRUSH: c_int = 0;

pub const CHAN_BODY: c_int = 4;
pub const ATTN_NORM: f32 = 0.8;
pub const VOL_NORM: f32 = 1.0;
pub const PITCH_NORM: c_int = 100;

pub const STEP_CONCRETE: c_int = 0;
pub const STEP_METAL: c_int = 1;
pub const STEP_DIRT: c_int = 2;
pub const STEP_VENT: c_int = 3;
pub const STEP_GRATE: c_int = 4;
pub const STEP_TILE: c_int = 5;
pub const STEP_SLOSH: c_int = 6;
pub const STEP_WADE: c_int = 7;
pub const STEP_LADDER: c_int = 8;
pub const STEP_SNOW: c_int = 9;

pub const CHAR_TEX_CONCRETE: u8 = b'C';
pub const CHAR_TEX_METAL: u8 = b'M';
pub const CHAR_TEX_DIRT: u8 = b'D';
pub const CHAR_TEX_VENT: u8 = b'V';
pub const CHAR_TEX_GRATE: u8 = b'G';
pub const CHAR_TEX_TILE: u8 = b'T';
pub const CHAR_TEX_SLOSH: u8 = b'S';
pub const CHAR_TEX_SNOW: u8 = b'N';

pub const MAX_TEXTURES: usize = 1024;
pub const MAX_TEXTURENAME_LENGHT: usize = 17;

pub const MAX_CLIP_PLANES: usize = 5;
pub const WJ_HEIGHT: c_int = 8;
pub const STOP_EPSILON: f64 = 0.1;
pub const MAX_CLIMB_SPEED: c_int = 200;
pub const PLAYER_DUCKING_MULTIPLIER: f64 = 0.333;
pub const PM_CHECKSTUCK_MINTIME: f64 = 0.05;
pub const PLAYER_LONGJUMP_SPEED: f32 = 350.0;
pub const TIME_TO_DUCK: f64 = 0.4;
pub const STUCK_MOVEUP: c_int = 1;
pub const PM_VEC_DUCK_VIEW: c_int = 12;
pub const PM_VEC_VIEW: c_int = 17;
pub const PM_DEAD_VIEWHEIGHT: c_int = -8;
pub const PM_PLAYER_MAX_SAFE_FALL_SPEED: c_int = 580;
pub const PM_PLAYER_MIN_BOUNCE_SPEED: c_int = 350;
pub const PM_PLAYER_FALL_PUNCH_THRESHHOLD: c_int = 250;
pub const BUNNYJUMP_MAX_SPEED_FACTOR: f32 = 1.2;
pub const HALF_HUMAN_HEIGHT: f32 = 36.0;

/// `rgv3tStuckTable` has 54 entries (the last stays zero).
pub const STUCK_TABLE: usize = 54;
