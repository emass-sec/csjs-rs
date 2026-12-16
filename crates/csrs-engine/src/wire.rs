// SPDX-License-Identifier: GPL-3.0-or-later
//! The boundary between the game's native network values and the protocol's byte images (S4 task 5c).
//!
//! The game hands the engine full-precision [`EntityState`], [`ClientData`] and [`WeaponData`] values
//! (`csrs_game::net`). The S3 delta codec (`csrs-delta`) works on byte images laid out as the C structures
//! (`entity_state_t`, `clientdata_t`, `weapon_data_t`, `movevars_t`), because its field tables address members by
//! offset, as the engine's `delta.lst` does. This module copies one into the other, member by member, without
//! rounding: quantization happens only when `csrs-delta` writes a field's bits. Nothing here is read back into the
//! simulation.
//!
//! Member offsets come from `csrs_delta::layout` and are looked up once per member name.

use std::collections::HashMap;
use std::sync::OnceLock;

use csrs_delta::layout::{layout, StructId};
use csrs_game::{ClientData, EntityState, MoveVars, Vec3, WeaponData};

fn offsets(id: StructId) -> &'static HashMap<String, usize> {
    static T: OnceLock<[HashMap<String, usize>; 6]> = OnceLock::new();
    let all = T.get_or_init(|| {
        let ids = [StructId::Event, StructId::MoveVars, StructId::UserCmd, StructId::ClientData, StructId::WeaponData, StructId::EntityState];
        ids.map(|i| layout(i).members.iter().map(|m| (m.name.clone(), m.offset)).collect())
    });
    &all[id as usize]
}

/// What lag compensation reads of a sent entity state (S4-R R3, `SV_SetupMoveInterpolant`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StateFields {
    pub number: i32,
    pub origin: Vec3,
    pub health: i32,
    pub effects: i32,
}

/// [`StateFields`] of an `entity_state_t` image.
pub(crate) fn entity_fields(img: &[u8]) -> StateFields {
    let o = offsets(StructId::EntityState);
    let i32_at = |name: &str| {
        let k = o[name];
        i32::from_le_bytes(img[k..k + 4].try_into().unwrap())
    };
    let f = |name: &str| f32::from_bits(i32_at(name) as u32);
    StateFields { number: i32_at("number"), origin: [f("origin[0]"), f("origin[1]"), f("origin[2]")], health: i32_at("health"), effects: i32_at("effects") }
}

/// A byte image being filled.
struct Img {
    id: StructId,
    bytes: Vec<u8>,
}

impl Img {
    fn new(id: StructId) -> Self {
        Img { id, bytes: vec![0; layout(id).size] }
    }
    fn at(&self, name: &str) -> usize {
        *offsets(self.id).get(name).unwrap_or_else(|| panic!("{:?} has no member {name}", self.id))
    }
    fn i32(&mut self, name: &str, v: i32) {
        let o = self.at(name);
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, name: &str, v: f32) {
        self.i32(name, v.to_bits() as i32);
    }
    fn i16(&mut self, name: &str, v: i16) {
        let o = self.at(name);
        self.bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn u8(&mut self, name: &str, v: u8) {
        let o = self.at(name);
        self.bytes[o] = v;
    }
    fn vec(&mut self, name: &str, v: Vec3) {
        for (k, x) in v.iter().enumerate() {
            self.f32(&format!("{name}[{k}]"), *x);
        }
    }
    fn chars(&mut self, name: &str, s: &[u8], size: usize) {
        let o = self.at(name);
        let n = s.len().min(size - 1);
        self.bytes[o..o + n].copy_from_slice(&s[..n]);
        self.bytes[o + n] = 0;
    }
}

/// `entity_state_t` for entity `number`: the game's state plus the engine's `number` (`msg_time` and
/// `messagenum` stay zero on the server, as `AddToFullPack` leaves them).
pub fn entity_image(number: u16, s: &EntityState) -> Vec<u8> {
    let mut m = Img::new(StructId::EntityState);
    m.i32("entityType", s.entity_type);
    m.i32("number", i32::from(number));
    m.vec("origin", s.origin);
    m.vec("angles", s.angles);
    m.i32("modelindex", s.modelindex);
    m.i32("sequence", s.sequence);
    m.f32("frame", s.frame);
    m.i32("colormap", s.colormap);
    m.i16("skin", s.skin);
    m.i16("solid", s.solid);
    m.i32("effects", s.effects);
    m.f32("scale", s.scale);
    m.u8("eflags", s.eflags);
    m.i32("rendermode", s.rendermode);
    m.i32("renderamt", s.renderamt);
    m.u8("rendercolor.r", s.rendercolor[0]);
    m.u8("rendercolor.g", s.rendercolor[1]);
    m.u8("rendercolor.b", s.rendercolor[2]);
    m.i32("renderfx", s.renderfx);
    m.i32("movetype", s.movetype);
    m.f32("animtime", s.animtime);
    m.f32("framerate", s.framerate);
    m.i32("body", s.body);
    for k in 0..4 {
        m.u8(&format!("controller[{k}]"), s.controller[k]);
        m.u8(&format!("blending[{k}]"), s.blending[k]);
    }
    m.vec("velocity", s.velocity);
    m.vec("mins", s.mins);
    m.vec("maxs", s.maxs);
    m.i32("aiment", s.aiment);
    m.i32("owner", s.owner);
    m.f32("friction", s.friction);
    m.f32("gravity", s.gravity);
    m.i32("team", s.team);
    m.i32("playerclass", s.playerclass);
    m.i32("health", s.health);
    m.i32("spectator", s.spectator);
    m.i32("weaponmodel", s.weaponmodel);
    m.i32("gaitsequence", s.gaitsequence);
    m.vec("basevelocity", s.basevelocity);
    m.i32("usehull", s.usehull);
    m.i32("oldbuttons", s.oldbuttons);
    m.i32("onground", s.onground);
    m.i32("iStepLeft", s.step_left);
    m.f32("flFallVelocity", s.fall_velocity);
    m.f32("fov", s.fov);
    m.i32("weaponanim", s.weaponanim);
    m.vec("startpos", s.startpos);
    m.vec("endpos", s.endpos);
    m.f32("impacttime", s.impacttime);
    m.f32("starttime", s.starttime);
    user4(&mut m, &s.iuser, &s.fuser, Some(&s.vuser));
    m.bytes
}

fn user4(m: &mut Img, iuser: &[i32; 4], fuser: &[f32; 4], vuser: Option<&[Vec3; 4]>) {
    for k in 0..4 {
        m.i32(&format!("iuser{}", k + 1), iuser[k]);
        m.f32(&format!("fuser{}", k + 1), fuser[k]);
        if let Some(v) = vuser {
            m.vec(&format!("vuser{}", k + 1), v[k]);
        }
    }
}

/// `clientdata_t`: the game's data plus `physinfo`, which every game copies from the engine
/// (`ENGINE_GETPHYSINFO`), so the engine fills it itself.
pub fn clientdata_image(c: &ClientData, physinfo: &str) -> Vec<u8> {
    let mut m = Img::new(StructId::ClientData);
    m.vec("origin", c.origin);
    m.vec("velocity", c.velocity);
    m.i32("viewmodel", c.viewmodel);
    m.vec("punchangle", c.punchangle);
    m.i32("flags", c.flags);
    m.i32("waterlevel", c.waterlevel);
    m.i32("watertype", c.watertype);
    m.vec("view_ofs", c.view_ofs);
    m.f32("health", c.health);
    m.i32("bInDuck", c.in_duck);
    m.i32("weapons", c.weapons);
    m.i32("flTimeStepSound", c.time_step_sound);
    m.i32("flDuckTime", c.duck_time);
    m.i32("flSwimTime", c.swim_time);
    m.i32("waterjumptime", c.waterjumptime);
    m.f32("maxspeed", c.maxspeed);
    m.f32("fov", c.fov);
    m.i32("weaponanim", c.weaponanim);
    m.i32("m_iId", c.id);
    m.i32("ammo_shells", c.ammo_shells);
    m.i32("ammo_nails", c.ammo_nails);
    m.i32("ammo_cells", c.ammo_cells);
    m.i32("ammo_rockets", c.ammo_rockets);
    m.f32("m_flNextAttack", c.next_attack);
    m.i32("tfstate", c.tfstate);
    m.i32("pushmsec", c.pushmsec);
    m.i32("deadflag", c.deadflag);
    m.chars("physinfo", physinfo.as_bytes(), csrs_delta::layout::MAX_PHYSINFO_STRING);
    user4(&mut m, &c.iuser, &c.fuser, Some(&c.vuser));
    m.bytes
}

/// `weapon_data_t`.
pub fn weapon_image(w: &WeaponData) -> Vec<u8> {
    let mut m = Img::new(StructId::WeaponData);
    m.i32("m_iId", w.id);
    m.i32("m_iClip", w.clip);
    m.f32("m_flNextPrimaryAttack", w.next_primary_attack);
    m.f32("m_flNextSecondaryAttack", w.next_secondary_attack);
    m.f32("m_flTimeWeaponIdle", w.time_weapon_idle);
    m.i32("m_fInReload", w.in_reload);
    m.i32("m_fInSpecialReload", w.in_special_reload);
    m.f32("m_flNextReload", w.next_reload);
    m.f32("m_flPumpTime", w.pump_time);
    m.f32("m_fReloadTime", w.reload_time);
    m.f32("m_fAimedDamage", w.aimed_damage);
    m.f32("m_fNextAimBonus", w.next_aim_bonus);
    m.i32("m_fInZoom", w.in_zoom);
    m.i32("m_iWeaponState", w.weapon_state);
    user4(&mut m, &w.iuser, &w.fuser, None);
    m.bytes
}

/// The engine's `movevars_t` (`SV_UpdateMovevars`, `sv_main.c:187-241`): the movement values, the sky, the
/// engine's feature bits, `entgravity` 1. Fog, `skydir` and `skyangle` are not set by any cvar on this server and
/// stay zero.
#[derive(Clone, Debug, PartialEq)]
pub struct WireMoveVars {
    pub mv: MoveVars,
    pub skyname: String,
    pub skycolor: Vec3,
    pub skyvec: Vec3,
    pub wateralpha: f32,
    pub features: i32,
}

pub fn movevars_image(v: &WireMoveVars) -> Vec<u8> {
    let mut m = Img::new(StructId::MoveVars);
    let mv = &v.mv;
    m.f32("gravity", mv.gravity);
    m.f32("stopspeed", mv.stopspeed);
    m.f32("maxspeed", mv.maxspeed);
    m.f32("spectatormaxspeed", mv.spectatormaxspeed);
    m.f32("accelerate", mv.accelerate);
    m.f32("airaccelerate", mv.airaccelerate);
    m.f32("wateraccelerate", mv.wateraccelerate);
    m.f32("friction", mv.friction);
    m.f32("edgefriction", mv.edgefriction);
    m.f32("waterfriction", mv.waterfriction);
    m.f32("entgravity", mv.entgravity);
    m.f32("bounce", mv.bounce);
    m.f32("stepsize", mv.stepsize);
    m.f32("maxvelocity", mv.maxvelocity);
    m.f32("zmax", mv.zmax);
    m.f32("waveHeight", mv.wave_height);
    m.i32("footsteps", i32::from(mv.footsteps));
    m.chars("skyName", v.skyname.as_bytes(), 32);
    m.f32("rollangle", mv.rollangle);
    m.f32("rollspeed", mv.rollspeed);
    m.vec("skycolor", v.skycolor);
    m.vec("skyvec", v.skyvec);
    m.i32("features", v.features);
    m.f32("wateralpha", v.wateralpha);
    m.bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use csrs_delta::layout::State;

    #[test]
    fn images_keep_full_precision() {
        let s = EntityState { origin: [1.0 / 3.0, -2.5, 1e-7], renderamt: 300, rendercolor: [1, 2, 3], controller: [9, 8, 7, 6], ..EntityState::default() };
        let st = State::from_bytes(StructId::EntityState, &entity_image(42, &s));
        assert_eq!(st.i32("number"), 42);
        assert_eq!(st.f32("origin[0]"), 1.0 / 3.0);
        assert_eq!(st.f32("origin[2]"), 1e-7);
        assert_eq!(st.i32("renderamt"), 300, "not clamped here: the delta field decides the bits");
        assert_eq!(st.u8("rendercolor.g"), 2);
        assert_eq!(st.u8("controller[3]"), 6);
        let cd = State::from_bytes(StructId::ClientData, &clientdata_image(&ClientData { health: 99.5, ..ClientData::default() }, "\\slj\\1"));
        assert_eq!(cd.f32("health"), 99.5);
        assert_eq!(cd.str("physinfo"), b"\\slj\\1");
    }
}
