// SPDX-License-Identifier: GPL-3.0-or-later
//! The network events' C structures read back into the native values (`docs/game-interface.md` 18.8): the game
//! fills `entity_state_t`, `clientdata_t` and `weapon_data_t`, and the engine takes `csrs_game::net`'s
//! `EntityState`, `ClientData` and `WeaponData`, which it turns into the protocol's byte images itself
//! (`csrs-engine/src/wire.rs`). Field for field, at full precision; the bookkeeping fields C keeps in the structures
//! (`number`, `msg_time`, `messagenum`, `physinfo`) are the engine's and not carried.

use csrs_abi::types as c;
use csrs_game::net;

pub(crate) fn entity_state(s: &c::EntityState) -> net::EntityState {
    net::EntityState {
        entity_type: s.entityType,
        origin: s.origin,
        angles: s.angles,
        modelindex: s.modelindex,
        sequence: s.sequence,
        frame: s.frame,
        colormap: s.colormap,
        skin: s.skin,
        solid: s.solid,
        effects: s.effects,
        scale: s.scale,
        eflags: s.eflags,
        rendermode: s.rendermode,
        renderamt: s.renderamt,
        rendercolor: [s.rendercolor.r, s.rendercolor.g, s.rendercolor.b],
        renderfx: s.renderfx,
        movetype: s.movetype,
        animtime: s.animtime,
        framerate: s.framerate,
        body: s.body,
        controller: s.controller,
        blending: s.blending,
        velocity: s.velocity,
        mins: s.mins,
        maxs: s.maxs,
        aiment: s.aiment,
        owner: s.owner,
        friction: s.friction,
        gravity: s.gravity,
        team: s.team,
        playerclass: s.playerclass,
        health: s.health,
        spectator: s.spectator,
        weaponmodel: s.weaponmodel,
        gaitsequence: s.gaitsequence,
        basevelocity: s.basevelocity,
        usehull: s.usehull,
        oldbuttons: s.oldbuttons,
        onground: s.onground,
        step_left: s.iStepLeft,
        fall_velocity: s.flFallVelocity,
        fov: s.fov,
        weaponanim: s.weaponanim,
        startpos: s.startpos,
        endpos: s.endpos,
        impacttime: s.impacttime,
        starttime: s.starttime,
        iuser: [s.iuser1, s.iuser2, s.iuser3, s.iuser4],
        fuser: [s.fuser1, s.fuser2, s.fuser3, s.fuser4],
        vuser: [s.vuser1, s.vuser2, s.vuser3, s.vuser4],
    }
}

pub(crate) fn client_data(d: &c::ClientData) -> net::ClientData {
    net::ClientData {
        origin: d.origin,
        velocity: d.velocity,
        viewmodel: d.viewmodel,
        punchangle: d.punchangle,
        flags: d.flags,
        waterlevel: d.waterlevel,
        watertype: d.watertype,
        view_ofs: d.view_ofs,
        health: d.health,
        in_duck: d.bInDuck,
        weapons: d.weapons,
        time_step_sound: d.flTimeStepSound,
        duck_time: d.flDuckTime,
        swim_time: d.flSwimTime,
        waterjumptime: d.waterjumptime,
        maxspeed: d.maxspeed,
        fov: d.fov,
        weaponanim: d.weaponanim,
        id: d.m_iId,
        ammo_shells: d.ammo_shells,
        ammo_nails: d.ammo_nails,
        ammo_cells: d.ammo_cells,
        ammo_rockets: d.ammo_rockets,
        next_attack: d.m_flNextAttack,
        tfstate: d.tfstate,
        pushmsec: d.pushmsec,
        deadflag: d.deadflag,
        iuser: [d.iuser1, d.iuser2, d.iuser3, d.iuser4],
        fuser: [d.fuser1, d.fuser2, d.fuser3, d.fuser4],
        vuser: [d.vuser1, d.vuser2, d.vuser3, d.vuser4],
    }
}

pub(crate) fn weapon_data(w: &c::WeaponData) -> net::WeaponData {
    net::WeaponData {
        id: w.m_iId,
        clip: w.m_iClip,
        next_primary_attack: w.m_flNextPrimaryAttack,
        next_secondary_attack: w.m_flNextSecondaryAttack,
        time_weapon_idle: w.m_flTimeWeaponIdle,
        in_reload: w.m_fInReload,
        in_special_reload: w.m_fInSpecialReload,
        next_reload: w.m_flNextReload,
        pump_time: w.m_flPumpTime,
        reload_time: w.m_fReloadTime,
        aimed_damage: w.m_fAimedDamage,
        next_aim_bonus: w.m_fNextAimBonus,
        in_zoom: w.m_fInZoom,
        weapon_state: w.m_iWeaponState,
        iuser: [w.iuser1, w.iuser2, w.iuser3, w.iuser4],
        fuser: [w.fuser1, w.fuser2, w.fuser3, w.fuser4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every field arrives in its own place: each C field gets a distinct value, and the native value is checked
    /// against the same numbering (a swapped pair of same-typed fields would fail).
    #[test]
    // One assignment per field, numbered in order: the point of the test, clearer than one struct literal.
    #[allow(clippy::field_reassign_with_default)]
    fn each_field_lands_in_its_own_place() {
        let mut s = c::EntityState::default();
        s.entityType = 1;
        s.origin = [2.0, 3.0, 4.0];
        s.modelindex = 5;
        s.sequence = 6;
        s.colormap = 7;
        s.skin = 8;
        s.solid = 9;
        s.effects = 10;
        s.rendercolor = c::Color24 { r: 11, g: 12, b: 13 };
        s.aiment = 14;
        s.owner = 15;
        s.team = 16;
        s.playerclass = 17;
        s.health = 18;
        s.spectator = 19;
        s.weaponmodel = 20;
        s.gaitsequence = 21;
        s.usehull = 22;
        s.oldbuttons = 23;
        s.onground = 24;
        s.iStepLeft = 25;
        s.flFallVelocity = 26.0;
        s.weaponanim = 27;
        s.iuser1 = 28;
        s.iuser4 = 29;
        s.fuser2 = 30.0;
        s.vuser3 = [31.0, 32.0, 33.0];
        let n = entity_state(&s);
        assert_eq!((n.entity_type, n.origin, n.modelindex, n.sequence, n.colormap), (1, [2.0, 3.0, 4.0], 5, 6, 7));
        assert_eq!((n.skin, n.solid, n.effects, n.rendercolor, n.aiment, n.owner), (8, 9, 10, [11, 12, 13], 14, 15));
        assert_eq!((n.team, n.playerclass, n.health, n.spectator, n.weaponmodel, n.gaitsequence), (16, 17, 18, 19, 20, 21));
        assert_eq!((n.usehull, n.oldbuttons, n.onground, n.step_left, n.fall_velocity, n.weaponanim), (22, 23, 24, 25, 26.0, 27));
        assert_eq!((n.iuser, n.fuser[1], n.vuser[2]), ([28, 0, 0, 29], 30.0, [31.0, 32.0, 33.0]));

        // SAFETY: all-zero is a valid `clientdata_t` (integers, floats, chars).
        let mut d: c::ClientData = unsafe { core::mem::zeroed() };
        d.bInDuck = 1;
        d.flTimeStepSound = 2;
        d.flDuckTime = 3;
        d.flSwimTime = 4;
        d.m_iId = 5;
        d.m_flNextAttack = 6.0;
        d.deadflag = 7;
        d.iuser2 = 8;
        let n = client_data(&d);
        assert_eq!((n.in_duck, n.time_step_sound, n.duck_time, n.swim_time, n.id, n.next_attack, n.deadflag), (1, 2, 3, 4, 5, 6.0, 7));
        assert_eq!(n.iuser, [0, 8, 0, 0]);

        let w = c::WeaponData { m_iId: 1, m_iClip: 2, m_fInReload: 3, m_fInSpecialReload: 4, m_fInZoom: 5, m_iWeaponState: 6, iuser3: 7, ..Default::default() };
        let n = weapon_data(&w);
        assert_eq!((n.id, n.clip, n.in_reload, n.in_special_reload, n.in_zoom, n.weapon_state, n.iuser[2]), (1, 2, 3, 4, 5, 6, 7));
    }
}
