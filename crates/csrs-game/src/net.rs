// SPDX-License-Identifier: GPL-3.0-or-later
//! The network side of a game (S4 task 5c): what a client is shown of each entity and of itself, and the messages a
//! game sends.
//!
//! **Three representations, kept apart.**
//! 1. The **record** ([`crate::Record`]) is authoritative: full-precision simulation state.
//! 2. The game's **network events** map it to an [`EntityState`], a [`ClientData`] or a [`WeaponData`]. These are
//!    still full-precision native values; the game decides *which* fields a client sees and how (ReGameDLL's
//!    `AddToFullPack`, `CreateBaseline`, `UpdateClientData`, `GetWeaponData`), not how they are quantized.
//! 3. The engine turns them into the protocol's byte images and delta-encodes them against what the client
//!    acknowledged (`csrs-delta`): only there are values quantized, and only on the wire. Nothing quantized ever
//!    flows back into the simulation (S3, task 4: values do not survive a round trip).
//!
//! The functions at the end are the default mapping, ported from S1's thin game library (`csrs-game-thin`,
//! `src/net.rs`, written for this repository after ReGameDLL's `dlls/client.cpp`, MIT), so a simple native game
//! need not write its own (`docs/game-interface.md`, section 9).

use crate::context::{Query, SetKind, VisSet};
use crate::id::{ClientId, EntityId};
use crate::record::Record;
use crate::types::{EntFlags, ModelIndex, MoveType, Solid, Vec3};

/// `ENTITY_NORMAL` and `ENTITY_BEAM` (`entity_state.h`).
pub const ENTITY_NORMAL: i32 = 1 << 0;
pub const ENTITY_BEAM: i32 = 1 << 1;
/// `EFLAG_SLERP` (`entity_state.h`): the client interpolates a stepping monster.
pub const EFLAG_SLERP: u8 = 1;
/// `EF_NODRAW`.
pub const EF_NODRAW: i32 = 128;
/// `MAX_LOCAL_WEAPONS`.
pub const MAX_WEAPONS: usize = 64;
/// `MAX_USERMSG_LENGTH` (`protocol.h`).
pub const MAX_USERMSG_LENGTH: usize = 2048;

/// What a client is shown of one entity (`entity_state_t` without the engine's bookkeeping fields `number`,
/// `msg_time` and `messagenum`: the engine knows the number and fills the rest).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntityState {
    pub entity_type: i32,
    pub origin: Vec3,
    pub angles: Vec3,
    pub modelindex: i32,
    pub sequence: i32,
    pub frame: f32,
    pub colormap: i32,
    pub skin: i16,
    pub solid: i16,
    pub effects: i32,
    pub scale: f32,
    pub eflags: u8,
    pub rendermode: i32,
    pub renderamt: i32,
    pub rendercolor: [u8; 3],
    pub renderfx: i32,
    pub movetype: i32,
    pub animtime: f32,
    pub framerate: f32,
    pub body: i32,
    pub controller: [u8; 4],
    pub blending: [u8; 4],
    pub velocity: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub aiment: i32,
    pub owner: i32,
    pub friction: f32,
    pub gravity: f32,
    pub team: i32,
    pub playerclass: i32,
    pub health: i32,
    pub spectator: i32,
    pub weaponmodel: i32,
    pub gaitsequence: i32,
    pub basevelocity: Vec3,
    pub usehull: i32,
    pub oldbuttons: i32,
    pub onground: i32,
    pub step_left: i32,
    pub fall_velocity: f32,
    pub fov: f32,
    pub weaponanim: i32,
    pub startpos: Vec3,
    pub endpos: Vec3,
    pub impacttime: f32,
    pub starttime: f32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
}

/// What a client is told about itself each frame (`clientdata_t`). `physinfo` is the engine's (the client's
/// physics info string), so it is not here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClientData {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub viewmodel: i32,
    pub punchangle: Vec3,
    pub flags: i32,
    pub waterlevel: i32,
    pub watertype: i32,
    pub view_ofs: Vec3,
    pub health: f32,
    pub in_duck: i32,
    pub weapons: i32,
    pub time_step_sound: i32,
    pub duck_time: i32,
    pub swim_time: i32,
    pub waterjumptime: i32,
    pub maxspeed: f32,
    pub fov: f32,
    pub weaponanim: i32,
    pub id: i32,
    pub ammo_shells: i32,
    pub ammo_nails: i32,
    pub ammo_cells: i32,
    pub ammo_rockets: i32,
    pub next_attack: f32,
    pub tfstate: i32,
    pub pushmsec: i32,
    pub deadflag: i32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
}

/// One weapon's predicted state (`weapon_data_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponData {
    pub id: i32,
    pub clip: i32,
    pub next_primary_attack: f32,
    pub next_secondary_attack: f32,
    pub time_weapon_idle: f32,
    pub in_reload: i32,
    pub in_special_reload: i32,
    pub next_reload: f32,
    pub pump_time: f32,
    pub reload_time: f32,
    pub aimed_damage: f32,
    pub next_aim_bonus: f32,
    pub in_zoom: i32,
    pub weapon_state: i32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
}

/// A registered user message: its id on the wire (60 and up).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UserMsgId(pub u8);

/// `FORCE_TYPE` (`eiface.h`): how a client proves a file is unmodified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForceType {
    /// The first four bytes of the file's MD5 must match the server's.
    ExactFile = 0,
    /// A model's bounds must equal the server's copy's.
    ModelSameBounds = 1,
    /// A model's bounds must lie inside the given box.
    ModelSpecifyBounds = 2,
    /// As `ModelSpecifyBounds` when the client has the file (the C server keeps no box for it, so it cannot pass).
    ModelSpecifyBoundsIfAvail = 3,
}

/// A user message's registered size: fixed (0..=2048 bytes, checked when sent) or variable (a size word on the
/// wire, `-1` in C).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgSize {
    Fixed(u16),
    Variable,
}

/// One `pfnWrite*` argument; the engine encodes it as the C engine does (`sv_game.c:2717-2823`).
#[derive(Clone, Debug, PartialEq)]
pub enum MsgArg {
    /// `WriteByte`: -1 is sent as 255.
    Byte(i32),
    Char(i32),
    Short(i32),
    Long(i32),
    /// `WriteAngle`: one byte, `(int)(a * 256 / 360) & 255`.
    Angle(f32),
    /// `WriteCoord`: a short of `(int)(v * 8)`.
    Coord(f32),
    /// `WriteString`: the bytes and a terminating 0.
    String(Vec<u8>),
    /// `WriteEntity`: a short; an entity number outside the map is refused.
    Entity(u16),
}

/// `pfnPlaybackEvent`'s arguments (`SV_PlaybackEventFull`, `sv_game.c:3999-4198`). `flags` are the `FEV_*` bits
/// (`common/event_flags.h`); `invoker` is `None` for a null or free edict; a null pointer for `origin` or `angles`
/// is `None`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventParams {
    pub flags: i32,
    pub invoker: Option<crate::EntityId>,
    pub index: u16,
    pub delay: f32,
    pub origin: Option<Vec3>,
    pub angles: Option<Vec3>,
    pub fparam1: f32,
    pub fparam2: f32,
    pub iparam1: i32,
    pub iparam2: i32,
    pub bparam1: i32,
    pub bparam2: i32,
}

/// `MSG_*` destinations (`common/const.h`), with their reliable variants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dest {
    /// `MSG_BROADCAST`: unreliable, every spawned client.
    Broadcast,
    /// `MSG_ONE`: reliable, one client.
    One(ClientId),
    /// `MSG_ONE_UNRELIABLE`.
    OneUnreliable(ClientId),
    /// `MSG_ALL`: reliable, every client.
    All,
    /// `MSG_INIT`: into the sign-on data while the map loads; like `All` afterwards.
    Init,
    /// `MSG_PVS` / `MSG_PAS` from a point, unreliable or (`reliable`) reliable.
    Pvs { origin: Vec3, reliable: bool },
    Pas { origin: Vec3, reliable: bool },
}

/// `SetupVisibility`'s answer: the sets the entity tests use, `None` for "everything" (a proxy, or no view).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewSets {
    pub pvs: Option<VisSet>,
    pub pas: Option<VisSet>,
}

/// What the engine says about one candidate in `AddToFullPack`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackCandidate {
    pub viewer: ClientId,
    pub entity: EntityId,
    /// `sv.hostflags`: bit 0 (`SVF_SKIPLOCALHOST`) when the viewer predicts its own weapons.
    pub host_flags: i32,
    /// A client slot (`1..=maxclients`).
    pub player: bool,
    /// The entity asked for the PAS (`EF_REQUEST_PHS`) instead of the PVS.
    pub use_pas: bool,
}

// ---- the default mapping ------------------------------------------------------------------------------------

/// The view origin ReGameDLL's `SetupVisibility` uses: `origin + view_ofs`, and for a ducked player the difference
/// between the standing and ducked hull centres added back (`VEC_HULL_MIN - VEC_DUCK_HULL_MIN`).
pub fn view_origin<R: Record + ?Sized>(r: &R) -> Vec3 {
    let (o, v) = (r.origin(), r.view_ofs());
    let mut out = [o[0] + v[0], o[1] + v[1], o[2] + v[2]];
    if r.flags().contains(EntFlags::DUCKING) {
        out[2] += -36.0 - -18.0;
    }
    out
}

/// `SetupVisibility` (`dlls/client.cpp`): the fat PVS and PAS around the viewer's eye. No sets for a viewer that is
/// not in the game, or one marked `FL_PROXY`.
pub fn default_setup_visibility<Q: Query + ?Sized>(q: &Q, viewer: ClientId) -> ViewSets {
    let Some(e) = q.client_entity(viewer) else { return ViewSets::default() };
    let Some(r) = q.ent(e) else { return ViewSets::default() };
    if r.flags().contains(EntFlags::PROXY) {
        return ViewSets::default();
    }
    let org = view_origin(r);
    ViewSets { pvs: Some(q.fat_set(org, SetKind::Pvs)), pas: Some(q.fat_set(org, SetKind::Pas)) }
}

/// `AddToFullPack`, as S1's library reduced ReGameDLL's: the host always sees itself; others are skipped when not
/// drawn, without a model, spectating, outside the set, or a "skip local host" entity the viewer owns and predicts.
/// Then the record's fields are copied (animation time truncated to the millisecond, as the C code does).
pub fn default_add_to_full_pack<Q: Query + ?Sized>(q: &mut Q, c: &PackCandidate, sets: &ViewSets) -> Option<EntityState> {
    let host = q.client_entity(c.viewer);
    let is_host = host == Some(c.entity);
    let r = q.ent(c.entity)?;
    if !is_host && r.effects() & EF_NODRAW == EF_NODRAW {
        return None;
    }
    if r.modelindex() == ModelIndex::NONE || q.string(r.model()).is_empty() {
        return None;
    }
    if r.flags().contains(EntFlags::SPECTATOR) && !is_host {
        return None;
    }
    let owner = r.owner();
    let skip_local = r.flags().contains(EntFlags::SKIPLOCALHOST);
    if !is_host {
        let set = if c.use_pas { sets.pas.as_ref() } else { sets.pvs.as_ref() };
        if q.check_visibility(c.entity, set) == crate::Visibility::Hidden {
            return None;
        }
    }
    if skip_local && c.host_flags & 1 != 0 && owner.is_some() && owner == host {
        return None;
    }
    let r = q.ent(c.entity)?;
    let maxc = i32::from(q.max_clients());
    let index_of = |e: Option<EntityId>| e.filter(|&e| q.resolve(e)).map_or(0, |e| i32::from(e.index()));
    let owner_index = index_of(r.owner());
    let weaponmodel = q.model_index(&q.string(r.weaponmodel())).map_or(0, |m| i32::from(m.0));
    let mut s = EntityState {
        entity_type: if r.flags().contains(EntFlags::CUSTOMENTITY) { ENTITY_BEAM } else { ENTITY_NORMAL },
        animtime: ((1000.0 * f64::from(r.animtime())) as i32) as f32 / 1000.0,
        origin: r.origin(),
        angles: r.angles(),
        mins: r.mins(),
        maxs: r.maxs(),
        startpos: r.startpos(),
        endpos: r.endpos(),
        impacttime: r.impacttime(),
        starttime: r.starttime(),
        modelindex: i32::from(r.modelindex().0),
        frame: r.frame(),
        skin: r.skin() as i16,
        effects: r.effects(),
        scale: r.scale(),
        solid: r.solid().0 as i16,
        colormap: r.colormap(),
        movetype: r.movetype().0,
        sequence: r.sequence(),
        framerate: r.framerate(),
        body: r.body(),
        controller: r.controller(),
        blending: [r.blending()[0], r.blending()[1], 0, 0],
        rendermode: r.rendermode(),
        renderamt: r.renderamt() as i32,
        renderfx: r.renderfx(),
        rendercolor: [r.rendercolor()[0] as u8, r.rendercolor()[1] as u8, r.rendercolor()[2] as u8],
        aiment: index_of(r.aiment()),
        owner: if (1..=maxc).contains(&owner_index) { owner_index } else { 0 },
        iuser: [0, 0, 0, r.iuser()[3]],
        ..EntityState::default()
    };
    if !c.player && r.animtime() != 0.0 && r.velocity() == [0.0; 3] {
        s.eflags |= EFLAG_SLERP;
    }
    if c.player {
        s.basevelocity = r.basevelocity();
        s.weaponmodel = weaponmodel;
        s.gaitsequence = r.gaitsequence();
        s.spectator = i32::from(r.flags().contains(EntFlags::SPECTATOR));
        s.friction = r.friction();
        s.gravity = r.gravity();
        s.usehull = i32::from(r.flags().contains(EntFlags::DUCKING));
        s.health = r.health() as i32;
    } else {
        s.playerclass = r.playerclass();
    }
    Some(s)
}

/// `CreateBaseline` as S1's library does it: a player slot gets the standing hull, its own number as colormap, the
/// player model and walking defaults; anything else its own fields.
pub fn default_baseline<R: Record + ?Sized>(r: &R, index: u16, player: bool, player_model: ModelIndex, hull: (Vec3, Vec3)) -> EntityState {
    let rc = r.rendercolor();
    let mut b = EntityState {
        origin: r.origin(),
        angles: r.angles(),
        frame: r.frame(),
        skin: r.skin() as i16,
        rendermode: i32::from(r.rendermode() as u8),
        renderamt: i32::from(r.renderamt() as i32 as u8),
        rendercolor: [rc[0] as u8, rc[1] as u8, rc[2] as u8],
        renderfx: i32::from(r.renderfx() as u8),
        scale: r.scale(),
        ..EntityState::default()
    };
    if player {
        b.mins = hull.0;
        b.maxs = hull.1;
        b.colormap = i32::from(index);
        b.modelindex = i32::from(player_model.0);
        b.friction = 1.0;
        b.movetype = MoveType::WALK.0;
        b.solid = Solid::SLIDEBOX.0 as i16;
        b.framerate = 1.0;
        b.gravity = 1.0;
    } else {
        b.mins = r.mins();
        b.maxs = r.maxs();
        b.modelindex = i32::from(r.modelindex().0);
        b.movetype = r.movetype().0;
        b.solid = r.solid().0 as i16;
        b.framerate = r.framerate();
        b.gravity = r.gravity();
    }
    b
}

/// `UpdateClientData` for a player without weapons, as S1's library does it: health never below 0, the view model
/// as an index, the movement state the client predicts from.
pub fn default_client_data<Q: Query + ?Sized>(q: &Q, c: ClientId) -> ClientData {
    let Some(r) = q.client_entity(c).and_then(|e| q.ent(e)) else { return ClientData::default() };
    let viewmodel = q.model_index(&q.string(r.viewmodel())).map_or(0, |m| i32::from(m.0));
    let iuser = r.iuser();
    let fuser = r.fuser();
    ClientData {
        flags: r.flags().0,
        health: r.health().max(0.0),
        viewmodel,
        waterlevel: r.waterlevel(),
        watertype: r.watertype(),
        weapons: r.weapons(),
        origin: r.origin(),
        velocity: r.velocity(),
        view_ofs: r.view_ofs(),
        punchangle: r.punchangle(),
        in_duck: r.in_duck(),
        time_step_sound: r.time_step_sound(),
        duck_time: r.duck_time(),
        swim_time: r.swim_time(),
        waterjumptime: r.teleport_time() as i32,
        maxspeed: r.maxspeed(),
        fov: r.fov(),
        weaponanim: r.weaponanim(),
        pushmsec: r.pushmsec(),
        iuser: [iuser[0], iuser[1], iuser[2], 0],
        fuser: [fuser[0], fuser[1], fuser[2], 0.0],
        ..ClientData::default()
    }
}
