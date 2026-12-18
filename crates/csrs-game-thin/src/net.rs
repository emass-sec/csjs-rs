// SPDX-License-Identifier: GPL-3.0-or-later
//! Networked state: what the engine sends to clients. Pure functions over the ABI structs; the
//! engine queries they need (visibility, model indices) are done by the caller and passed in.
//!
//! The field choices follow ReGameDLL's `client.cpp` (`AddToFullPack`, `CreateBaseline`,
//! `UpdateClientData`, `GetHullBounds`, `SetupVisibility`, read 2026-12-08), reduced to what the
//! S1 slice uses: no PVS caching, no group masks, no player occlusion, no observer modes, no
//! weapons. The differences are listed in `docs/s1-results.md`.

use csrs_abi::consts::*;
use csrs_abi::{ClientData, EntVars, EntityState, Vec3};

pub const VEC_HULL_MIN: Vec3 = [-16.0, -16.0, -36.0];
pub const VEC_HULL_MAX: Vec3 = [16.0, 16.0, 36.0];
pub const VEC_DUCK_HULL_MIN: Vec3 = [-16.0, -16.0, -18.0];
pub const VEC_DUCK_HULL_MAX: Vec3 = [16.0, 16.0, 32.0];
pub const VEC_VIEW: Vec3 = [0.0, 0.0, 17.0];

/// `GetHullBounds`: 0 standing, 1 ducked, 2 point; anything else is not a game hull.
pub fn hull_bounds(hull: i32) -> Option<(Vec3, Vec3)> {
    match hull {
        0 => Some((VEC_HULL_MIN, VEC_HULL_MAX)),
        1 => Some((VEC_DUCK_HULL_MIN, VEC_DUCK_HULL_MAX)),
        2 => Some(([0.0; 3], [0.0; 3])),
        _ => None,
    }
}

/// The eye position used for the PVS (`SetupVisibility`): a ducked player's origin is the duck
/// hull's centre, so the standing-hull difference is added back.
pub fn view_origin(v: &EntVars) -> Vec3 {
    let mut o = [v.origin[0] + v.view_ofs[0], v.origin[1] + v.view_ofs[1], v.origin[2] + v.view_ofs[2]];
    if v.flags & FL_DUCKING != 0 {
        for (i, o) in o.iter_mut().enumerate() {
            *o += VEC_HULL_MIN[i] - VEC_DUCK_HULL_MIN[i];
        }
    }
    o
}

/// What `AddToFullPack` needs besides the two entities' fields.
pub struct PackInputs {
    pub e: i32,
    pub is_host: bool,
    pub player: bool,
    pub hostflags: i32,
    /// The entity's model string is non-empty.
    pub has_model: bool,
    /// `pfnCheckVisibility` against the client's PVS/PAS (only asked for entities other than the host).
    pub visible: bool,
    /// Edict index of `aiment`, of `owner` (0 for none), and the model index of `weaponmodel`.
    pub aiment: i32,
    pub owner: i32,
    pub owner_is_host: bool,
    pub weaponmodel_index: i32,
    pub max_clients: i32,
}

/// Decides whether the entity goes to this client and fills its state. Returns false to skip it.
pub fn add_to_full_pack(state: &mut EntityState, ent: &EntVars, inp: &PackInputs) -> bool {
    if !inp.is_host && ent.effects & EF_NODRAW == EF_NODRAW {
        return false;
    }
    if ent.modelindex == 0 || !inp.has_model {
        return false;
    }
    if ent.flags & FL_SPECTATOR == FL_SPECTATOR && !inp.is_host {
        return false;
    }
    if !inp.is_host && !inp.visible {
        return false;
    }
    if ent.flags & FL_SKIPLOCALHOST == FL_SKIPLOCALHOST && inp.hostflags & 1 != 0 && inp.owner_is_host {
        return false;
    }

    *state = EntityState::default();
    state.number = inp.e;
    state.entityType = if ent.flags & FL_CUSTOMENTITY != 0 { ENTITY_BEAM } else { ENTITY_NORMAL };
    // Animation time to the millisecond, as the C code truncates it.
    state.animtime = ((1000.0 * ent.animtime as f64) as i32) as f32 / 1000.0;
    state.origin = ent.origin;
    state.angles = ent.angles;
    state.mins = ent.mins;
    state.maxs = ent.maxs;
    state.startpos = ent.startpos;
    state.endpos = ent.endpos;
    state.impacttime = ent.impacttime;
    state.starttime = ent.starttime;
    state.modelindex = ent.modelindex;
    state.frame = ent.frame;
    state.skin = ent.skin as i16;
    state.effects = ent.effects;
    if !inp.player && ent.animtime != 0.0 && ent.velocity == [0.0; 3] {
        state.eflags |= EFLAG_SLERP;
    }
    state.scale = ent.scale;
    state.solid = ent.solid as i16;
    state.colormap = ent.colormap;
    state.movetype = ent.movetype;
    state.sequence = ent.sequence;
    state.framerate = ent.framerate;
    state.body = ent.body;
    state.controller = ent.controller;
    state.blending[0] = ent.blending[0];
    state.blending[1] = ent.blending[1];
    state.rendermode = ent.rendermode;
    state.renderamt = ent.renderamt as i32;
    state.renderfx = ent.renderfx;
    state.rendercolor.r = ent.rendercolor[0] as u8;
    state.rendercolor.g = ent.rendercolor[1] as u8;
    state.rendercolor.b = ent.rendercolor[2] as u8;
    state.aiment = inp.aiment;
    state.owner = if inp.owner >= 1 && inp.owner <= inp.max_clients { inp.owner } else { 0 };
    if inp.player {
        state.basevelocity = ent.basevelocity;
        state.weaponmodel = inp.weaponmodel_index;
        state.gaitsequence = ent.gaitsequence;
        state.spectator = (ent.flags & FL_SPECTATOR != 0) as i32;
        state.friction = ent.friction;
        state.gravity = ent.gravity;
        state.usehull = (ent.flags & FL_DUCKING != 0) as i32;
        state.health = ent.health as i32;
    } else {
        state.playerclass = ent.playerclass;
    }
    state.iuser4 = ent.iuser4;
    true
}

/// `CreateBaseline`. `player_hull` is the engine's standing hull (`player_mins/maxs`, passed by
/// pointer in this engine).
pub fn create_baseline(player: bool, eindex: i32, b: &mut EntityState, ent: &EntVars, playermodelindex: i32, player_hull: (Vec3, Vec3)) {
    b.origin = ent.origin;
    b.angles = ent.angles;
    b.frame = ent.frame;
    b.skin = ent.skin as i16;
    b.rendermode = ent.rendermode as u8 as i32;
    b.renderamt = ent.renderamt as u8 as i32;
    b.rendercolor.r = ent.rendercolor[0] as u8;
    b.rendercolor.g = ent.rendercolor[1] as u8;
    b.rendercolor.b = ent.rendercolor[2] as u8;
    b.renderfx = ent.renderfx as u8 as i32;
    if player {
        b.mins = player_hull.0;
        b.maxs = player_hull.1;
        b.colormap = eindex;
        b.modelindex = playermodelindex;
        b.friction = 1.0;
        b.movetype = MOVETYPE_WALK;
        b.solid = SOLID_SLIDEBOX as i16;
        b.scale = ent.scale;
        b.framerate = 1.0;
        b.gravity = 1.0;
    } else {
        b.mins = ent.mins;
        b.maxs = ent.maxs;
        b.colormap = 0;
        b.modelindex = ent.modelindex;
        b.movetype = ent.movetype;
        b.scale = ent.scale;
        b.solid = ent.solid as i16;
        b.framerate = ent.framerate;
        b.gravity = ent.gravity;
    }
}

/// `UpdateClientData` for a player with no weapons. `cd` arrives zeroed from the engine;
/// `physinfo` is filled by the caller. `viewmodel_index` is the model index of `viewmodel`.
pub fn update_client_data(cd: &mut ClientData, v: &EntVars, viewmodel_index: i32) {
    cd.flags = v.flags;
    cd.health = v.health.max(0.0);
    cd.viewmodel = viewmodel_index;
    cd.waterlevel = v.waterlevel;
    cd.watertype = v.watertype;
    cd.weapons = v.weapons;
    cd.origin = v.origin;
    cd.velocity = v.velocity;
    cd.view_ofs = v.view_ofs;
    cd.punchangle = v.punchangle;
    cd.bInDuck = v.bInDuck;
    cd.flTimeStepSound = v.flTimeStepSound;
    cd.flDuckTime = v.flDuckTime;
    cd.flSwimTime = v.flSwimTime;
    cd.waterjumptime = v.teleport_time as i32;
    cd.maxspeed = v.maxspeed;
    cd.fov = v.fov;
    cd.weaponanim = v.weaponanim;
    cd.pushmsec = v.pushmsec;
    cd.iuser1 = v.iuser1;
    cd.iuser2 = v.iuser2;
    // ReGameDLL sends its own iuser3 bits (can shoot, freeze time, bomb zone, shield) or-ed with
    // pev->iuser3. With no weapons, no rounds and no zones, all of them are 0 here.
    cd.iuser3 = v.iuser3;
    cd.fuser1 = v.fuser1;
    cd.fuser2 = v.fuser2;
    cd.fuser3 = v.fuser3;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_vars() -> EntVars {
        // SAFETY: EntVars is plain old data (numbers and raw pointers); all-zero is valid.
        unsafe { core::mem::zeroed() }
    }
    fn inputs(e: i32, is_host: bool, player: bool) -> PackInputs {
        PackInputs {
            e,
            is_host,
            player,
            hostflags: 0,
            has_model: true,
            visible: true,
            aiment: 0,
            owner: 0,
            owner_is_host: false,
            weaponmodel_index: 0,
            max_clients: 16,
        }
    }

    #[test]
    fn hulls_match_the_movement_code() {
        assert_eq!(hull_bounds(0), Some(([-16.0, -16.0, -36.0], [16.0, 16.0, 36.0])));
        assert_eq!(hull_bounds(1), Some(([-16.0, -16.0, -18.0], [16.0, 16.0, 32.0])));
        assert_eq!(hull_bounds(2), Some(([0.0; 3], [0.0; 3])));
        assert_eq!(hull_bounds(3), None);
        assert_eq!(hull_bounds(-1), None);
    }

    #[test]
    fn pack_skips_invisible_and_modelless() {
        let mut s = EntityState::default();
        let mut v = zero_vars();
        v.modelindex = 3;
        assert!(add_to_full_pack(&mut s, &v, &inputs(5, false, false)));
        v.effects = EF_NODRAW;
        assert!(!add_to_full_pack(&mut s, &v, &inputs(5, false, false)));
        assert!(add_to_full_pack(&mut s, &v, &inputs(1, true, true)), "the host always sees itself");
        v.effects = 0;
        let mut i = inputs(5, false, false);
        i.visible = false;
        assert!(!add_to_full_pack(&mut s, &v, &i));
        v.modelindex = 0;
        assert!(!add_to_full_pack(&mut s, &v, &inputs(5, false, false)));
    }

    #[test]
    fn pack_player_fields() {
        let mut s = EntityState::default();
        let mut v = zero_vars();
        v.modelindex = 7;
        v.origin = [1.0, 2.0, 3.0];
        v.flags = FL_CLIENT | FL_DUCKING;
        v.health = 99.7;
        v.friction = 1.0;
        v.gravity = 1.0;
        v.animtime = 1.23456;
        assert!(add_to_full_pack(&mut s, &v, &inputs(1, true, true)));
        assert_eq!(s.number, 1);
        assert_eq!(s.entityType, ENTITY_NORMAL);
        assert_eq!(s.origin, [1.0, 2.0, 3.0]);
        assert_eq!(s.usehull, 1);
        assert_eq!(s.health, 99);
        assert_eq!(s.animtime, 1.234);
        assert_eq!(s.eflags, 0, "players never get slerp");
    }

    #[test]
    fn view_origin_ducked() {
        let mut v = zero_vars();
        v.origin = [0.0, 0.0, 100.0];
        v.view_ofs = VEC_VIEW;
        assert_eq!(view_origin(&v), [0.0, 0.0, 117.0]);
        v.flags = FL_DUCKING;
        v.view_ofs = [0.0, 0.0, 12.0];
        assert_eq!(view_origin(&v), [0.0, 0.0, 94.0]);
    }

    #[test]
    fn client_data_clamps_health() {
        // SAFETY: plain old data.
        let mut cd: ClientData = unsafe { core::mem::zeroed() };
        let mut v = zero_vars();
        v.health = -5.0;
        v.maxspeed = 240.0;
        v.weapons = 1 << 31;
        update_client_data(&mut cd, &v, 0);
        assert_eq!(cd.health, 0.0);
        assert_eq!(cd.maxspeed, 240.0);
        assert_eq!(cd.weapons, 1 << 31);
    }
}
