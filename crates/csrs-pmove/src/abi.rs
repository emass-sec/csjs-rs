// SPDX-License-Identifier: GPL-3.0-or-later
//! `#[repr(C)]` mirrors of the structures the movement code shares with the engine, as the game
//! library sees them (ReGameDLL's `pm_shared/pm_defs.h`, `common/pmtrace.h`, `common/usercmd.h`,
//! `pm_shared/pm_movevars.h`, `engine/bspfile.h` hull). They follow the Half-Life SDK interface
//! structures, so the Valve SDK terms in `NOTICE` apply.
//!
//! On 32-bit targets (i386, wasm32) every offset is asserted below against the values measured with
//! the C compiler (`crates/csrs-spy/src/pmq.rs` `layout`, `src/record.rs` `pm`,
//! `experiments/client-parity/layout`). The engine's own `playermove_t` is 4 bytes longer (Xash3D
//! appends `PM_TraceSurface`); the game library never reads past `PM_TraceLineEx`.

use core::ffi::{c_char, c_int, c_void};

pub type Vec3 = [f32; 3];

pub const MAX_PHYSENTS: usize = 600;
pub const MAX_MOVEENTS: usize = 64;
pub const MAX_PHYSINFO_STRING: usize = 256;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PhysEnt {
    pub name: [c_char; 32],
    pub player: c_int,
    pub origin: Vec3,
    /// `model_s *`, opaque here: only passed back to the engine.
    pub model: *mut c_void,
    pub studiomodel: *mut c_void,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub info: c_int,
    pub angles: Vec3,
    pub solid: c_int,
    pub skin: c_int,
    pub rendermode: c_int,
    pub frame: f32,
    pub sequence: c_int,
    pub controller: [u8; 4],
    pub blending: [u8; 2],
    pub movetype: c_int,
    pub takedamage: c_int,
    pub blooddecal: c_int,
    pub team: c_int,
    pub classnumber: c_int,
    pub iuser: [c_int; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PmPlane {
    pub normal: Vec3,
    pub dist: f32,
}

/// `pmtrace_t`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PmTrace {
    pub allsolid: c_int,
    pub startsolid: c_int,
    pub inopen: c_int,
    pub inwater: c_int,
    pub fraction: f32,
    pub endpos: Vec3,
    pub plane: PmPlane,
    pub ent: c_int,
    pub deltavelocity: Vec3,
    pub hitgroup: c_int,
}

/// The engine's `trace_t` (`PM_TraceModel`'s result).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Trace {
    pub allsolid: c_int,
    pub startsolid: c_int,
    pub inopen: c_int,
    pub inwater: c_int,
    pub fraction: f32,
    pub endpos: Vec3,
    pub plane: PmPlane,
    /// `edict_t *`.
    pub ent: *mut c_void,
    pub hitgroup: c_int,
}

impl Default for Trace {
    fn default() -> Self {
        Trace {
            allsolid: 0,
            startsolid: 0,
            inopen: 0,
            inwater: 0,
            fraction: 0.0,
            endpos: [0.0; 3],
            plane: PmPlane::default(),
            ent: core::ptr::null_mut(),
            hitgroup: 0,
        }
    }
}

/// `hull_t`: only `firstclipnode` is read by the movement code.
#[repr(C)]
pub struct Hull {
    pub clipnodes: *mut c_void,
    pub planes: *mut c_void,
    pub firstclipnode: c_int,
    pub lastclipnode: c_int,
    pub clip_mins: Vec3,
    pub clip_maxs: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct UserCmd {
    pub lerp_msec: i16,
    pub msec: u8,
    pub viewangles: Vec3,
    pub forwardmove: f32,
    pub sidemove: f32,
    pub upmove: f32,
    pub lightlevel: u8,
    pub buttons: u16,
    pub impulse: u8,
    pub weaponselect: u8,
    pub impact_index: c_int,
    pub impact_position: Vec3,
}

/// `movevars_t` as the game library declares it (Xash3D's own is longer; the extra fields follow).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MoveVars {
    pub gravity: f32,
    pub stopspeed: f32,
    pub maxspeed: f32,
    pub spectatormaxspeed: f32,
    pub accelerate: f32,
    pub airaccelerate: f32,
    pub wateraccelerate: f32,
    pub friction: f32,
    pub edgefriction: f32,
    pub waterfriction: f32,
    pub entgravity: f32,
    pub bounce: f32,
    pub stepsize: f32,
    pub maxvelocity: f32,
    pub zmax: f32,
    pub wave_height: f32,
    pub footsteps: c_int,
    pub sky_name: [c_char; 32],
    pub rollangle: f32,
    pub rollspeed: f32,
    pub skycolor: [f32; 3],
    pub skyvec: [f32; 3],
}

pub type FnInfoValueForKey = unsafe extern "C" fn(s: *const c_char, key: *const c_char) -> *const c_char;
pub type FnParticle = unsafe extern "C" fn(origin: *mut f32, color: c_int, life: f32, zpos: c_int, zvel: c_int);
pub type FnTestPlayerPosition = unsafe extern "C" fn(pos: *mut f32, ptrace: *mut PmTrace) -> c_int;
pub type FnConNPrintf = unsafe extern "C" fn(idx: c_int, fmt: *const c_char, ...);
pub type FnConPrintf = unsafe extern "C" fn(fmt: *const c_char, ...);
pub type FnSysFloatTime = unsafe extern "C" fn() -> f64;
pub type FnStuckTouch = unsafe extern "C" fn(hitent: c_int, ptraceresult: *mut PmTrace);
pub type FnPointContents = unsafe extern "C" fn(p: *mut f32, truecontents: *mut c_int) -> c_int;
pub type FnTruePointContents = unsafe extern "C" fn(p: *mut f32) -> c_int;
pub type FnHullPointContents = unsafe extern "C" fn(hull: *mut Hull, num: c_int, p: *mut f32) -> c_int;
pub type FnPlayerTrace = unsafe extern "C" fn(start: *mut f32, end: *mut f32, trace_flags: c_int, ignore_pe: c_int) -> PmTrace;
pub type FnTraceLine =
    unsafe extern "C" fn(start: *mut f32, end: *mut f32, flags: c_int, usehull: c_int, ignore_pe: c_int) -> *mut PmTrace;
pub type FnRandomLong = unsafe extern "C" fn(lo: c_int, hi: c_int) -> c_int;
pub type FnRandomFloat = unsafe extern "C" fn(lo: f32, hi: f32) -> f32;
pub type FnGetModelType = unsafe extern "C" fn(model: *mut c_void) -> c_int;
pub type FnGetModelBounds = unsafe extern "C" fn(model: *mut c_void, mins: *mut f32, maxs: *mut f32);
pub type FnHullForBsp = unsafe extern "C" fn(pe: *mut PhysEnt, offset: *mut f32) -> *mut c_void;
pub type FnTraceModel = unsafe extern "C" fn(pe: *mut PhysEnt, start: *mut f32, end: *mut f32, trace: *mut Trace) -> f32;
pub type FnComFileSize = unsafe extern "C" fn(name: *mut c_char) -> c_int;
pub type FnComLoadFile = unsafe extern "C" fn(path: *mut c_char, usehunk: c_int, length: *mut c_int) -> *mut u8;
pub type FnComFreeFile = unsafe extern "C" fn(buffer: *mut c_void);
pub type FnMemfgets =
    unsafe extern "C" fn(mem: *mut u8, size: c_int, pos: *mut c_int, buf: *mut c_char, bufsize: c_int) -> *mut c_char;
pub type FnPlaySound =
    unsafe extern "C" fn(channel: c_int, sample: *const c_char, volume: f32, attenuation: f32, flags: c_int, pitch: c_int);
pub type FnTraceTexture = unsafe extern "C" fn(ground: c_int, start: *mut f32, end: *mut f32) -> *const c_char;
pub type FnPlaybackEventFull = unsafe extern "C" fn(
    flags: c_int,
    clientindex: c_int,
    eventindex: u16,
    delay: f32,
    origin: *mut f32,
    angles: *mut f32,
    fparam1: f32,
    fparam2: f32,
    iparam1: c_int,
    iparam2: c_int,
    bparam1: c_int,
    bparam2: c_int,
);
pub type FnIgnore = unsafe extern "C" fn(pe: *mut PhysEnt) -> c_int;
pub type FnPlayerTraceEx = unsafe extern "C" fn(start: *mut f32, end: *mut f32, trace_flags: c_int, ignore: FnIgnore) -> PmTrace;
pub type FnTestPlayerPositionEx = unsafe extern "C" fn(pos: *mut f32, ptrace: *mut PmTrace, ignore: FnIgnore) -> c_int;
pub type FnTraceLineEx =
    unsafe extern "C" fn(start: *mut f32, end: *mut f32, flags: c_int, usehull: c_int, ignore: FnIgnore) -> *mut PmTrace;

/// `playermove_t`. Field names follow the C header.
#[repr(C)]
#[allow(non_snake_case)]
pub struct PlayerMove {
    pub player_index: c_int,
    pub server: c_int,
    pub multiplayer: c_int,
    pub time: f32,
    pub frametime: f32,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub origin: Vec3,
    pub angles: Vec3,
    pub oldangles: Vec3,
    pub velocity: Vec3,
    pub movedir: Vec3,
    pub basevelocity: Vec3,
    pub view_ofs: Vec3,
    pub flDuckTime: f32,
    pub bInDuck: c_int,
    pub flTimeStepSound: c_int,
    pub iStepLeft: c_int,
    pub flFallVelocity: f32,
    pub punchangle: Vec3,
    pub flSwimTime: f32,
    pub flNextPrimaryAttack: f32,
    pub effects: c_int,
    pub flags: c_int,
    pub usehull: c_int,
    pub gravity: f32,
    pub friction: f32,
    pub oldbuttons: c_int,
    pub waterjumptime: f32,
    pub dead: c_int,
    pub deadflag: c_int,
    pub spectator: c_int,
    pub movetype: c_int,
    pub onground: c_int,
    pub waterlevel: c_int,
    pub watertype: c_int,
    pub oldwaterlevel: c_int,
    pub sztexturename: [u8; 256],
    pub chtexturetype: u8,
    pub maxspeed: f32,
    pub clientmaxspeed: f32,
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
    pub numphysent: c_int,
    pub physents: [PhysEnt; MAX_PHYSENTS],
    pub nummoveent: c_int,
    pub moveents: [PhysEnt; MAX_MOVEENTS],
    pub numvisent: c_int,
    pub visents: [PhysEnt; MAX_PHYSENTS],
    pub cmd: UserCmd,
    pub numtouch: c_int,
    pub touchindex: [PmTrace; MAX_PHYSENTS],
    pub physinfo: [c_char; MAX_PHYSINFO_STRING],
    pub movevars: *mut MoveVars,
    pub player_mins: [Vec3; 4],
    pub player_maxs: [Vec3; 4],
    pub PM_Info_ValueForKey: Option<FnInfoValueForKey>,
    pub PM_Particle: Option<FnParticle>,
    pub PM_TestPlayerPosition: Option<FnTestPlayerPosition>,
    pub Con_NPrintf: Option<FnConNPrintf>,
    pub Con_DPrintf: Option<FnConPrintf>,
    pub Con_Printf: Option<FnConPrintf>,
    pub Sys_FloatTime: Option<FnSysFloatTime>,
    pub PM_StuckTouch: Option<FnStuckTouch>,
    pub PM_PointContents: Option<FnPointContents>,
    pub PM_TruePointContents: Option<FnTruePointContents>,
    pub PM_HullPointContents: Option<FnHullPointContents>,
    pub PM_PlayerTrace: Option<FnPlayerTrace>,
    pub PM_TraceLine: Option<FnTraceLine>,
    pub RandomLong: Option<FnRandomLong>,
    pub RandomFloat: Option<FnRandomFloat>,
    pub PM_GetModelType: Option<FnGetModelType>,
    pub PM_GetModelBounds: Option<FnGetModelBounds>,
    pub PM_HullForBsp: Option<FnHullForBsp>,
    pub PM_TraceModel: Option<FnTraceModel>,
    pub COM_FileSize: Option<FnComFileSize>,
    pub COM_LoadFile: Option<FnComLoadFile>,
    pub COM_FreeFile: Option<FnComFreeFile>,
    pub memfgets: Option<FnMemfgets>,
    pub runfuncs: c_int,
    pub PM_PlaySound: Option<FnPlaySound>,
    pub PM_TraceTexture: Option<FnTraceTexture>,
    pub PM_PlaybackEventFull: Option<FnPlaybackEventFull>,
    pub PM_PlayerTraceEx: Option<FnPlayerTraceEx>,
    pub PM_TestPlayerPositionEx: Option<FnTestPlayerPositionEx>,
    pub PM_TraceLineEx: Option<FnTraceLineEx>,
}

/// Layout checks against the C compiler's measurements (32-bit pointers: i386 and wasm32).
#[cfg(target_pointer_width = "32")]
mod layout {
    use super::*;
    use core::mem::{offset_of, size_of};
    const _: () = {
        assert!(size_of::<PhysEnt>() == 224);
        assert!(offset_of!(PhysEnt, model) == 48);
        assert!(offset_of!(PhysEnt, movetype) == 124);
        assert!(size_of::<PmTrace>() == 68);
        assert!(offset_of!(PmTrace, ent) == 48);
        assert!(size_of::<Trace>() == 56);
        assert!(size_of::<Hull>() == 40);
        assert!(offset_of!(Hull, firstclipnode) == 8);
        assert!(size_of::<UserCmd>() == 52);
        assert!(offset_of!(UserCmd, msec) == 2);
        assert!(offset_of!(UserCmd, viewangles) == 4);
        assert!(offset_of!(UserCmd, forwardmove) == 16);
        assert!(offset_of!(UserCmd, buttons) == 30);
        assert!(offset_of!(UserCmd, impact_index) == 36);
        assert!(size_of::<MoveVars>() == 132);
        assert!(offset_of!(PlayerMove, origin) == 56);
        assert!(offset_of!(PlayerMove, velocity) == 92);
        assert!(offset_of!(PlayerMove, flags) == 184);
        assert!(offset_of!(PlayerMove, usehull) == 188);
        assert!(offset_of!(PlayerMove, onground) == 224);
        assert!(offset_of!(PlayerMove, sztexturename) == 240);
        assert!(offset_of!(PlayerMove, chtexturetype) == 496);
        assert!(offset_of!(PlayerMove, maxspeed) == 500);
        assert!(offset_of!(PlayerMove, numphysent) == 588);
        assert!(offset_of!(PlayerMove, physents) == 592);
        assert!(offset_of!(PlayerMove, nummoveent) == 134_992);
        assert!(offset_of!(PlayerMove, moveents) == 134_996);
        assert!(offset_of!(PlayerMove, numvisent) == 149_332);
        assert!(offset_of!(PlayerMove, visents) == 149_336);
        assert!(offset_of!(PlayerMove, cmd) == 283_736);
        assert!(offset_of!(PlayerMove, numtouch) == 283_788);
        assert!(offset_of!(PlayerMove, touchindex) == 283_792);
        assert!(offset_of!(PlayerMove, physinfo) == 324_592);
        assert!(offset_of!(PlayerMove, movevars) == 324_848);
        assert!(offset_of!(PlayerMove, player_mins) == 324_852);
        assert!(offset_of!(PlayerMove, runfuncs) == 325_040);
        assert!(size_of::<PlayerMove>() == 325_068);
    };
}
