// SPDX-License-Identifier: GPL-3.0-or-later
//! Player movement against the native world: [`csrs_pmove::World`] answered by [`csrs_world::PmWorld`], with
//! no C engine and no `unsafe` (`docs/game-interface.md`, section 13, item 4).
//!
//! **Why a crate of its own.** `csrs-pmove` keeps ReGameDLL's `playermove_t` in place (it is `csrs-abi`'s
//! `#[repr(C)]` struct), so anything that depends on it depends on the C ABI crate. D21's exit criterion says
//! `csrs-engine` must not. Design decision G5 put this adapter in `csrs-engine`; that would break the criterion,
//! so it lives here instead, used by native games (`csrs-game-synth`) and the parity tools, never by the engine.
//! The engine lends the world (map, studio models, bones, hull sizes) as plain `csrs-world` values; the game
//! wraps them in an [`Adapter`] to run `csrs_pmove::pm_move`.
//!
//! **Pointers become tokens.** The C struct has pointer fields the movement code passes back to the host
//! (`physent_t::model`, the hull of `PM_HullForBsp`, `COM_LoadFile`'s buffer). This adapter stores small
//! integers in them ([`ModelToken`], hull and file handles) with `ptr::without_provenance_mut`, and reads them
//! back with `addr()`. Nothing is ever dereferenced, so a wrong or stale token is a refused query
//! ([`Adapter::error`]), never a memory access. The movement code itself only compares `model` with null
//! (`PM_CheckStuck`), which the tokens preserve (none is zero).
//!
//! **What the host supplies.** World queries are answered here, bit for bit with the engine (`pm_trace.c`,
//! `pm_surface.c`, `crtlib.c`, `infostring.c`). The rest (random numbers, the clock, sounds, console text, files)
//! comes from a [`MoveHost`]: the engine's generator and resources in a server, the recorded answers in a
//! replay. Every callback is reported to [`MoveHost::on_callback`] first, so a replay can check the order.

#![forbid(unsafe_code)]

mod state;
pub use state::{c_movevars, c_usercmd, read_state, with_world, write_state, PlayerMover};

use core::ffi::{c_char, c_int, c_void, CStr};

use csrs_pmove::abi::{MoveVars, PhysEnt as CPhysEnt, PlayerMove, PmTrace, Trace as CTrace, UserCmd, Vec3, MAX_PHYSENTS};
use csrs_pmove::world::{ConArgs, EntList, EntRef, HullRef};
use csrs_pmove::World;
use csrs_world::studio::{Bones, Studio, StudioRef};
use csrs_world::{Error, Map, ModelRef, PhysEnt, PlayerHulls, PmWorld, Trace};

/// The `playermove_t` callbacks, numbered by their field order in `pm_shared/pm_defs.h` (the numbering of the
/// format v2 recordings, `docs/pmove-format.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
pub enum Callback {
    InfoValueForKey = 1,
    TestPlayerPosition = 3,
    ConDPrintf = 5,
    ConPrintf = 6,
    SysFloatTime = 7,
    StuckTouch = 8,
    PointContents = 9,
    HullPointContents = 11,
    PlayerTrace = 12,
    RandomLong = 14,
    GetModelType = 16,
    GetModelBounds = 17,
    HullForBsp = 18,
    TraceModel = 19,
    ComLoadFile = 21,
    ComFreeFile = 22,
    Memfgets = 23,
    PlaySound = 24,
    TraceTexture = 25,
}

/// What the movement code asks that is not a world query.
pub trait MoveHost {
    /// Called on entry to every callback, before it is answered.
    fn on_callback(&mut self, _cb: Callback) {}
    /// `RandomLong` (the engine's `COM_RandomLong`).
    fn random_long(&mut self, lo: i32, hi: i32) -> i32;
    /// `Sys_FloatTime`: the engine's real time in seconds (the stuck check's rate limit reads it).
    fn sys_float_time(&mut self) -> f64;
    /// `PM_PlaySound`: the engine starts the sound on the moving player (`sv_pmove.c:386-394`).
    fn play_sound(&mut self, channel: i32, sample: &CStr, volume: f32, attenuation: f32, flags: i32, pitch: i32);
    /// `Con_Printf` / `Con_DPrintf`.
    fn console(&mut self, _developer: bool, _fmt: &CStr, _args: &[i32]) {}
    /// `COM_LoadFile`: the file's bytes, or `None` when it is missing.
    fn load_file(&mut self, path: &CStr) -> Option<Vec<u8>>;
}

/// The engine's part of the movement world, lent for one call: everything a query needs besides the player-move
/// struct itself.
#[derive(Clone, Copy)]
pub struct MoveEnv<'a> {
    pub map: &'a Map,
    /// `pmove->player_mins`/`player_maxs` as the engine set them (the game's `GetHullBounds`).
    pub hulls: &'a PlayerHulls,
    pub studio: Option<&'a Studio>,
    pub bones: &'a dyn Bones,
    pub features: csrs_world::consts::Features,
}

impl core::fmt::Debug for MoveEnv<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MoveEnv").field("hulls", self.hulls).field("studio", &self.studio.is_some()).finish_non_exhaustive()
    }
}

/// What a `physent_t::model` token stands for. `pfnGetModelType` answers the `modtype_t` of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelToken {
    /// A brush model of the map (`*n`, or 0 for the world).
    Brush(u32),
    /// A studio model: its index in [`Studio::models`].
    Studio(u32),
    /// A model the collision code treats as empty (sprites, alias models), with its `modtype_t`.
    Other(i32),
}

/// `modtype_t` (`common/com_model.h:42-49`).
pub mod modtype {
    pub const BAD: i32 = -1;
    pub const BRUSH: i32 = 0;
    pub const SPRITE: i32 = 1;
    pub const ALIAS: i32 = 2;
    pub const STUDIO: i32 = 3;
}

const TAG_BRUSH: usize = 1;
const TAG_STUDIO: usize = 2;
const TAG_OTHER: usize = 3;

impl ModelToken {
    /// The pointer value stored in `physent_t::model` or `studiomodel`. Never null, never dereferenced.
    pub fn to_ptr(self) -> *mut c_void {
        let v = match self {
            ModelToken::Brush(n) => (n as usize) << 2 | TAG_BRUSH,
            ModelToken::Studio(n) => (n as usize) << 2 | TAG_STUDIO,
            ModelToken::Other(t) => ((t as u32 as usize) & 0xFF) << 2 | TAG_OTHER,
        };
        core::ptr::without_provenance_mut(v)
    }

    /// The token a pointer field holds; `None` for null or a value no token has.
    pub fn from_ptr(p: *const c_void) -> Option<ModelToken> {
        let v = p.addr();
        match v & 3 {
            TAG_BRUSH => u32::try_from(v >> 2).ok().map(ModelToken::Brush),
            TAG_STUDIO => u32::try_from(v >> 2).ok().map(ModelToken::Studio),
            TAG_OTHER => Some(ModelToken::Other((v >> 2) as u8 as i8 as i32)),
            _ => None,
        }
    }

    /// The token for a collision model reference.
    pub fn of_model(m: ModelRef) -> ModelToken {
        match m {
            ModelRef::Brush(n) => ModelToken::Brush(n as u32),
            ModelRef::Studio(s) => ModelToken::Studio(s.id),
            ModelRef::Other => ModelToken::Other(modtype::SPRITE),
        }
    }
}

/// A `playermove_t` with every field zero, every pointer null and every callback unset, on the heap (325,072 bytes
/// on i386). Safe code: the struct's fields are all public and the arrays are of `Copy` elements.
pub fn new_player_move() -> Box<PlayerMove> {
    let pe = zero_physent();
    let tr = PmTrace::default();
    Box::new(PlayerMove {
        player_index: 0,
        server: 0,
        multiplayer: 0,
        time: 0.0,
        frametime: 0.0,
        forward: [0.0; 3],
        right: [0.0; 3],
        up: [0.0; 3],
        origin: [0.0; 3],
        angles: [0.0; 3],
        oldangles: [0.0; 3],
        velocity: [0.0; 3],
        movedir: [0.0; 3],
        basevelocity: [0.0; 3],
        view_ofs: [0.0; 3],
        flDuckTime: 0.0,
        bInDuck: 0,
        flTimeStepSound: 0,
        iStepLeft: 0,
        flFallVelocity: 0.0,
        punchangle: [0.0; 3],
        flSwimTime: 0.0,
        flNextPrimaryAttack: 0.0,
        effects: 0,
        flags: 0,
        usehull: 0,
        gravity: 0.0,
        friction: 0.0,
        oldbuttons: 0,
        waterjumptime: 0.0,
        dead: 0,
        deadflag: 0,
        spectator: 0,
        movetype: 0,
        onground: 0,
        waterlevel: 0,
        watertype: 0,
        oldwaterlevel: 0,
        sztexturename: [0; 256],
        chtexturetype: 0,
        maxspeed: 0.0,
        clientmaxspeed: 0.0,
        iuser1: 0,
        iuser2: 0,
        iuser3: 0,
        iuser4: 0,
        fuser1: 0.0,
        fuser2: 0.0,
        fuser3: 0.0,
        fuser4: 0.0,
        vuser1: [0.0; 3],
        vuser2: [0.0; 3],
        vuser3: [0.0; 3],
        vuser4: [0.0; 3],
        numphysent: 0,
        physents: [pe; MAX_PHYSENTS],
        nummoveent: 0,
        moveents: [pe; csrs_pmove::abi::MAX_MOVEENTS],
        numvisent: 0,
        visents: [pe; MAX_PHYSENTS],
        cmd: UserCmd::default(),
        numtouch: 0,
        touchindex: [tr; MAX_PHYSENTS],
        physinfo: [0; csrs_pmove::abi::MAX_PHYSINFO_STRING],
        movevars: core::ptr::null_mut(),
        player_mins: [[0.0; 3]; 4],
        player_maxs: [[0.0; 3]; 4],
        PM_Info_ValueForKey: None,
        PM_Particle: None,
        PM_TestPlayerPosition: None,
        Con_NPrintf: None,
        Con_DPrintf: None,
        Con_Printf: None,
        Sys_FloatTime: None,
        PM_StuckTouch: None,
        PM_PointContents: None,
        PM_TruePointContents: None,
        PM_HullPointContents: None,
        PM_PlayerTrace: None,
        PM_TraceLine: None,
        RandomLong: None,
        RandomFloat: None,
        PM_GetModelType: None,
        PM_GetModelBounds: None,
        PM_HullForBsp: None,
        PM_TraceModel: None,
        COM_FileSize: None,
        COM_LoadFile: None,
        COM_FreeFile: None,
        memfgets: None,
        runfuncs: 0,
        PM_PlaySound: None,
        PM_TraceTexture: None,
        PM_PlaybackEventFull: None,
        PM_PlayerTraceEx: None,
        PM_TestPlayerPositionEx: None,
        PM_TraceLineEx: None,
    })
}

/// A `physent_t` with every field zero and null pointers.
pub fn zero_physent() -> CPhysEnt {
    CPhysEnt {
        name: [0; 32],
        player: 0,
        origin: [0.0; 3],
        model: core::ptr::null_mut(),
        studiomodel: core::ptr::null_mut(),
        mins: [0.0; 3],
        maxs: [0.0; 3],
        info: 0,
        angles: [0.0; 3],
        solid: 0,
        skin: 0,
        rendermode: 0,
        frame: 0.0,
        sequence: 0,
        controller: [0; 4],
        blending: [0; 2],
        movetype: 0,
        takedamage: 0,
        blooddecal: 0,
        team: 0,
        classnumber: 0,
        iuser: [0; 4],
        fuser: [0.0; 4],
        vuser: [[0.0; 3]; 4],
    }
}

/// `movevars_t` with every field zero.
pub fn zero_movevars() -> MoveVars {
    MoveVars {
        gravity: 0.0,
        stopspeed: 0.0,
        maxspeed: 0.0,
        spectatormaxspeed: 0.0,
        accelerate: 0.0,
        airaccelerate: 0.0,
        wateraccelerate: 0.0,
        friction: 0.0,
        edgefriction: 0.0,
        waterfriction: 0.0,
        entgravity: 0.0,
        bounce: 0.0,
        stepsize: 0.0,
        maxvelocity: 0.0,
        zmax: 0.0,
        wave_height: 0.0,
        footsteps: 0,
        sky_name: [0; 32],
        rollangle: 0.0,
        rollspeed: 0.0,
        skycolor: [0.0; 3],
        skyvec: [0.0; 3],
    }
}

/// The collision view of a C physent: the fields `csrs-world` reads, with the model tokens decoded. A token that
/// names no model of `env` is an error (the C engine would have followed a bad pointer).
pub fn physent_of(env: &MoveEnv<'_>, pe: &CPhysEnt) -> Result<PhysEnt, Error> {
    let model = match ModelToken::from_ptr(pe.model) {
        _ if pe.model.is_null() => None,
        Some(ModelToken::Brush(n)) => {
            let n = n as usize;
            env.map.model(n)?;
            Some(ModelRef::Brush(n))
        }
        Some(ModelToken::Studio(id)) => Some(ModelRef::Studio(studio_ref(env, id)?)),
        Some(ModelToken::Other(_)) => Some(ModelRef::Other),
        None => return Err(Error::Malformed("physent model is not a token")),
    };
    let studio = match ModelToken::from_ptr(pe.studiomodel) {
        _ if pe.studiomodel.is_null() => None,
        Some(ModelToken::Studio(id)) => Some(studio_ref(env, id)?),
        _ => return Err(Error::Malformed("physent studiomodel is not a studio token")),
    };
    Ok(PhysEnt {
        origin: pe.origin,
        angles: pe.angles,
        mins: pe.mins,
        maxs: pe.maxs,
        solid: pe.solid,
        skin: pe.skin,
        rendermode: pe.rendermode,
        model,
        studio,
        frame: pe.frame,
        sequence: pe.sequence,
        controller: pe.controller,
        blending: pe.blending,
    })
}

fn studio_ref(env: &MoveEnv<'_>, id: u32) -> Result<StudioRef, Error> {
    let st = env.studio.ok_or(Error::Malformed("studio token without studio models"))?;
    let m = st.models.get(id as usize).ok_or(Error::Malformed("studio token out of range"))?;
    Ok(StudioRef { id, flags: m.flags })
}

/// One movement call's world: the engine's [`MoveEnv`], the host, and the call's entity lists decoded once from
/// the struct (the movement code never changes them).
pub struct Adapter<'a, H: MoveHost> {
    env: MoveEnv<'a>,
    host: &'a mut H,
    lists: [Vec<PhysEnt>; 3],
    /// `PM_HullForBsp` answers: (list, index, `usehull` at the time); the token is the position + 1.
    hulls: Vec<(EntList, usize, i32)>,
    /// `COM_LoadFile` buffers; the token is the position + 1, `None` once freed.
    files: Vec<Option<Vec<u8>>>,
    error: Option<Error>,
}

impl<H: MoveHost> core::fmt::Debug for Adapter<'_, H> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Adapter").field("lists", &self.lists.each_ref().map(Vec::len)).field("error", &self.error).finish_non_exhaustive()
    }
}

impl<'a, H: MoveHost> Adapter<'a, H> {
    /// Reads the entity lists of `pm` (as many as `numphysent`, `nummoveent` and `numvisent` say). A count out of
    /// range or a bad token is kept as the adapter's error, and the lists stop there.
    pub fn new(env: MoveEnv<'a>, host: &'a mut H, pm: &PlayerMove) -> Self {
        let mut a = Adapter { env, host, lists: Default::default(), hulls: Vec::new(), files: Vec::new(), error: None };
        let counts = [(pm.numphysent, &pm.physents[..]), (pm.nummoveent, &pm.moveents[..]), (pm.numvisent, &pm.visents[..])];
        for (list, (n, arr)) in counts.into_iter().enumerate() {
            let Some(ents) = usize::try_from(n).ok().and_then(|n| arr.get(..n)) else {
                a.fail(Error::Malformed("entity count out of range"));
                continue;
            };
            for pe in ents {
                match physent_of(&a.env, pe) {
                    Ok(p) => a.lists[list].push(p),
                    Err(e) => {
                        a.fail(e);
                        break;
                    }
                }
            }
        }
        a
    }

    /// The first query that could not be answered, if any. Its caller got a neutral answer (an empty trace, empty
    /// contents), so the movement result is not meaningful when this is set.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    /// The physents as the collision code sees them.
    pub fn physents(&self) -> &[PhysEnt] {
        &self.lists[0]
    }

    fn fail(&mut self, e: Error) {
        self.error.get_or_insert(e);
    }

    fn world<'s>(&'s self, ents: &'s [PhysEnt], usehull: i32) -> PmWorld<'s> {
        PmWorld { map: self.env.map, hulls: self.env.hulls, ents, usehull, features: self.env.features, studio: self.env.studio, bones: self.env.bones }
    }

    fn list(&self, l: EntList) -> &[PhysEnt] {
        &self.lists[match l {
            EntList::Phys => 0,
            EntList::Move => 1,
            EntList::Vis => 2,
        }]
    }

    fn ok<T>(&mut self, r: Result<T, Error>, neutral: T) -> T {
        r.unwrap_or_else(|e| {
            self.fail(e);
            neutral
        })
    }
}

/// `pmtrace_t` from a trace: `ent` is the physent index or -1; `deltavelocity` is zero in a fresh trace.
pub fn pmtrace(t: &Trace) -> PmTrace {
    PmTrace {
        allsolid: t.allsolid.into(),
        startsolid: t.startsolid.into(),
        inopen: t.inopen.into(),
        inwater: t.inwater.into(),
        fraction: t.fraction,
        endpos: t.endpos,
        plane: csrs_pmove::abi::PmPlane { normal: t.plane.normal, dist: t.plane.dist },
        ent: t.ent.map_or(-1, |e| e as c_int),
        deltavelocity: [0.0; 3],
        hitgroup: t.hitgroup,
    }
}

fn neutral_trace(end: Vec3) -> Trace {
    Trace { fraction: 1.0, endpos: end, ent: None, ..Trace::default() }
}

/// `Info_ValueForKey` (`common/infostring.c:186-228`), on bytes up to the first NUL: the value of `key`, or empty.
/// Keys and values are cut at 127 bytes, as the engine's buffers are.
pub fn info_value_for_key<'s>(s: &'s [u8], key: &[u8]) -> &'s [u8] {
    const MAX: usize = 128 - 1;
    let s = &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())];
    let mut i = usize::from(s.first() == Some(&b'\\'));
    loop {
        let k0 = i;
        while i - k0 < MAX && s.get(i) != Some(&b'\\') {
            if i >= s.len() {
                return &[];
            }
            i += 1;
        }
        let k = &s[k0..i];
        i += 1;
        let v0 = i.min(s.len());
        while i < s.len() && i - v0 < MAX && s[i] != b'\\' {
            i += 1;
        }
        let v = &s[v0..i.min(s.len())];
        if k == key {
            return v;
        }
        if i >= s.len() {
            return &[];
        }
        i += 1;
    }
}

/// `Q_memfgets` (`public/crtlib.c:25-46`): the next line of `data` from `*pos`, newline included, copied into
/// `dst` like `Q_strncpy` (stops at a NUL, at most `dst.len() - 1` bytes, then a NUL). False at the end.
pub fn memfgets(data: &[u8], pos: &mut c_int, dst: &mut [u8]) -> bool {
    let Ok(start) = usize::try_from(*pos) else { return false };
    if dst.is_empty() || start >= data.len() {
        return false;
    }
    let rest = &data[start..];
    let line = rest.iter().position(|&b| b == b'\n').map_or(rest.len(), |n| n + 1);
    let limit = (line + 1).min(dst.len()) - 1;
    let n = rest[..limit].iter().position(|&b| b == 0).unwrap_or(limit);
    dst[..n].copy_from_slice(&rest[..n]);
    dst[n] = 0;
    *pos += line as c_int;
    true
}

fn cstr_bytes(s: &[c_char]) -> Vec<u8> {
    s.iter().map(|&c| c as u8).take_while(|&b| b != 0).collect()
}

impl<H: MoveHost> World for Adapter<'_, H> {
    fn player_trace(&mut self, pm: &mut PlayerMove, start: Vec3, end: Vec3, trace_flags: c_int, ignore_pe: c_int) -> PmTrace {
        self.host.on_callback(Callback::PlayerTrace);
        let r = self.world(&self.lists[0], pm.usehull).player_trace(start, end, trace_flags, ignore_pe);
        let t = self.ok(r, neutral_trace(end));
        pmtrace(&t)
    }

    fn test_player_position(&mut self, pm: &mut PlayerMove, pos: Vec3, trace: Option<&mut PmTrace>) -> c_int {
        self.host.on_callback(Callback::TestPlayerPosition);
        // The engine computes the out trace at `pmove->origin` as it is now (`pm_trace.c:528-647`).
        let r = self.world(&self.lists[0], pm.usehull).test_player_position(pos, pm.origin);
        let (hit, t) = self.ok(r, (-1, neutral_trace(pm.origin)));
        if let Some(out) = trace {
            *out = pmtrace(&t);
        }
        hit
    }

    fn point_contents(&mut self, pm: &mut PlayerMove, p: Vec3, truecontents: Option<&mut c_int>) -> c_int {
        self.host.on_callback(Callback::PointContents);
        let r = self.world(&self.lists[0], pm.usehull).point_contents(p);
        let (c, truec) = self.ok(r, (csrs_world::consts::contents::EMPTY, csrs_world::consts::contents::EMPTY));
        if let Some(out) = truecontents {
            *out = truec;
        }
        c
    }

    fn hull_point_contents(&mut self, _pm: &mut PlayerMove, hull: HullRef, num: c_int, p: Vec3) -> c_int {
        self.host.on_callback(Callback::HullPointContents);
        let Some(&(list, index, usehull)) = hull.ptr.addr().checked_sub(1).and_then(|i| self.hulls.get(i)) else {
            self.fail(Error::Malformed("hull token from no PM_HullForBsp of this call"));
            return csrs_world::consts::contents::EMPTY;
        };
        let ents = self.list(list);
        let r = ents
            .get(index)
            .ok_or(Error::Malformed("hull token names a missing physent"))
            .and_then(|pe| self.world(ents, usehull).hull_for_bsp(pe))
            .and_then(|(h, _, _)| h.point_contents(num, p));
        self.ok(r, csrs_world::consts::contents::EMPTY)
    }

    fn hull_for_bsp(&mut self, pm: &mut PlayerMove, pe: EntRef, offset: &mut Vec3) -> HullRef {
        self.host.on_callback(Callback::HullForBsp);
        let ents = self.list(pe.list);
        let r = ents
            .get(pe.index)
            .ok_or(Error::Malformed("physent out of range"))
            .and_then(|e| self.world(ents, pm.usehull).hull_for_bsp(e))
            .map(|(h, _, off)| (h.firstclipnode, off));
        match r {
            Ok((firstclipnode, off)) => {
                *offset = off;
                self.hulls.push((pe.list, pe.index, pm.usehull));
                HullRef { ptr: core::ptr::without_provenance_mut(self.hulls.len()), firstclipnode }
            }
            Err(e) => {
                self.fail(e);
                HullRef { ptr: core::ptr::null_mut(), firstclipnode: 0 }
            }
        }
    }

    fn get_model_type(&mut self, _pm: &mut PlayerMove, model: *mut c_void) -> c_int {
        self.host.on_callback(Callback::GetModelType);
        match ModelToken::from_ptr(model) {
            _ if model.is_null() => modtype::BAD,
            Some(ModelToken::Brush(_)) => modtype::BRUSH,
            Some(ModelToken::Studio(_)) => modtype::STUDIO,
            Some(ModelToken::Other(t)) => t,
            None => {
                self.fail(Error::Malformed("model is not a token"));
                modtype::BAD
            }
        }
    }

    fn get_model_bounds(&mut self, _pm: &mut PlayerMove, model: *mut c_void, mins: &mut Vec3, maxs: &mut Vec3) {
        self.host.on_callback(Callback::GetModelBounds);
        let r = match ModelToken::from_ptr(model) {
            _ if model.is_null() => Ok(([0.0; 3], [0.0; 3])),
            Some(ModelToken::Brush(n)) => self.env.map.model(n as usize).map(|m| (m.mins, m.maxs)),
            Some(_) => Err(Error::Unsupported("PM_GetModelBounds of a non-brush model")),
            None => Err(Error::Malformed("model is not a token")),
        };
        (*mins, *maxs) = self.ok(r, ([0.0; 3], [0.0; 3]));
    }

    fn trace_model(&mut self, _pm: &mut PlayerMove, pe: EntRef, start: Vec3, end: Vec3, trace: &mut CTrace) -> f32 {
        self.host.on_callback(Callback::TraceModel);
        let ents = self.list(pe.list);
        let r = self.world(ents, 2).trace_model(pe.index, start, end);
        let t = self.ok(r, neutral_trace(end));
        *trace = CTrace {
            allsolid: t.allsolid.into(),
            startsolid: t.startsolid.into(),
            inopen: t.inopen.into(),
            inwater: t.inwater.into(),
            fraction: t.fraction,
            endpos: t.endpos,
            plane: csrs_pmove::abi::PmPlane { normal: t.plane.normal, dist: t.plane.dist },
            ent: core::ptr::null_mut(),
            hitgroup: t.hitgroup,
        };
        t.fraction
    }

    fn stuck_touch(&mut self, pm: &mut PlayerMove, hitent: c_int, trace: &mut PmTrace) {
        self.host.on_callback(Callback::StuckTouch);
        // `PM_StuckTouch` (`pm_trace.c:849-864`).
        let n = usize::try_from(pm.numtouch).unwrap_or(0).min(MAX_PHYSENTS);
        if pm.touchindex[..n].iter().any(|t| t.ent == hitent) || n >= MAX_PHYSENTS {
            return;
        }
        trace.deltavelocity = pm.velocity;
        trace.ent = hitent;
        pm.touchindex[n] = *trace;
        pm.numtouch = n as c_int + 1;
    }

    fn trace_texture(&mut self, pm: &mut PlayerMove, ground: c_int, start: Vec3, end: Vec3) -> Option<[u8; 32]> {
        self.host.on_callback(Callback::TraceTexture);
        let r = self.world(&self.lists[0], pm.usehull).trace_texture(ground, start, end);
        let sid = self.ok(r, None)?;
        let name = self.env.map.surface_texture(sid)?;
        let mut out = [0u8; 32];
        let n = name.len().min(32);
        out[..n].copy_from_slice(&name[..n]);
        Some(out)
    }

    fn physinfo_value_first_byte(&mut self, pm: &mut PlayerMove, key: &CStr) -> u8 {
        self.host.on_callback(Callback::InfoValueForKey);
        let info = cstr_bytes(&pm.physinfo);
        info_value_for_key(&info, key.to_bytes()).first().copied().unwrap_or(0)
    }

    fn random_long(&mut self, _pm: &mut PlayerMove, lo: c_int, hi: c_int) -> c_int {
        self.host.on_callback(Callback::RandomLong);
        self.host.random_long(lo, hi)
    }

    fn sys_float_time(&mut self, _pm: &mut PlayerMove) -> f64 {
        self.host.on_callback(Callback::SysFloatTime);
        self.host.sys_float_time()
    }

    fn play_sound(&mut self, _pm: &mut PlayerMove, channel: c_int, sample: &CStr, volume: f32, attenuation: f32, flags: c_int, pitch: c_int) {
        self.host.on_callback(Callback::PlaySound);
        self.host.play_sound(channel, sample, volume, attenuation, flags, pitch);
    }

    fn con_printf(&mut self, _pm: &mut PlayerMove, fmt: &CStr, args: ConArgs) {
        self.host.on_callback(Callback::ConPrintf);
        self.host.console(false, fmt, args);
    }

    fn con_dprintf(&mut self, _pm: &mut PlayerMove, fmt: &CStr, args: ConArgs) {
        self.host.on_callback(Callback::ConDPrintf);
        self.host.console(true, fmt, args);
    }

    fn load_file(&mut self, _pm: &mut PlayerMove, path: &CStr, _usehunk: c_int, length: &mut c_int) -> *mut u8 {
        self.host.on_callback(Callback::ComLoadFile);
        match self.host.load_file(path) {
            Some(bytes) => {
                *length = c_int::try_from(bytes.len()).unwrap_or(c_int::MAX);
                self.files.push(Some(bytes));
                core::ptr::without_provenance_mut(self.files.len())
            }
            None => {
                *length = 0;
                core::ptr::null_mut()
            }
        }
    }

    fn memfgets(&mut self, _pm: &mut PlayerMove, file: *mut u8, size: c_int, pos: &mut c_int, buf: &mut [u8]) -> bool {
        self.host.on_callback(Callback::Memfgets);
        let Some(Some(data)) = file.addr().checked_sub(1).and_then(|i| self.files.get(i)) else {
            // The engine returns NULL for a null buffer; any other unknown handle is ours to refuse.
            if !file.is_null() {
                self.fail(Error::Malformed("memfgets on a file this call did not load"));
            }
            return false;
        };
        let len = usize::try_from(size).unwrap_or(0).min(data.len());
        memfgets(&data[..len], pos, buf)
    }

    fn free_file(&mut self, _pm: &mut PlayerMove, file: *mut u8) {
        self.host.on_callback(Callback::ComFreeFile);
        if let Some(slot) = file.addr().checked_sub(1).and_then(|i| self.files.get_mut(i)) {
            *slot = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_trip_and_are_never_null() {
        for t in [ModelToken::Brush(0), ModelToken::Brush(400), ModelToken::Studio(0), ModelToken::Studio(7), ModelToken::Other(modtype::SPRITE), ModelToken::Other(modtype::ALIAS)] {
            let p = t.to_ptr();
            assert!(!p.is_null());
            assert_eq!(ModelToken::from_ptr(p), Some(t));
        }
        assert_eq!(ModelToken::from_ptr(core::ptr::without_provenance(4)), None);
    }

    #[test]
    fn info_value_matches_the_engine_rules() {
        let s = b"\\slj\\1\\jc\\0\\empty\\\\last\\x\0junk";
        assert_eq!(info_value_for_key(s, b"slj"), b"1");
        assert_eq!(info_value_for_key(s, b"jc"), b"0");
        assert_eq!(info_value_for_key(s, b"empty"), b"");
        assert_eq!(info_value_for_key(s, b"last"), b"x");
        assert_eq!(info_value_for_key(s, b"junk"), b"");
        assert_eq!(info_value_for_key(b"", b"slj"), b"");
        assert_eq!(info_value_for_key(b"noslash\\v", b"noslash"), b"v");
    }

    #[test]
    fn memfgets_matches_q_memfgets() {
        let data = b"ab\ncd\0e\nlast";
        let mut pos = 0;
        let mut buf = [0xFFu8; 8];
        assert!(memfgets(data, &mut pos, &mut buf));
        assert_eq!(&buf[..4], b"ab\n\0");
        assert_eq!(pos, 3);
        assert!(memfgets(data, &mut pos, &mut buf));
        assert_eq!(&buf[..3], b"cd\0", "a NUL inside the line ends the copy");
        assert_eq!(pos, 8, "but the offset moves past the whole line");
        let mut small = [0u8; 3];
        assert!(memfgets(data, &mut pos, &mut small));
        assert_eq!(&small, b"la\0");
        assert_eq!(pos, 12);
        assert!(!memfgets(data, &mut pos, &mut buf));
    }
}
