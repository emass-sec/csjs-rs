// SPDX-License-Identifier: GPL-3.0-or-later
//! The S1 game: map entities reduced to world geometry and spawn points, players who join as
//! counter-terrorists and spawn at once, and the eight HUD messages. No weapons, money, rounds or
//! teams beyond a fixed one (D17 keeps S1 to joining, spawning, walking, jumping, ducking and the
//! basic HUD).
//!
//! Behaviour follows ReGameDLL where the slice overlaps it (spawn fields from `CBasePlayer::Spawn`,
//! world settings from `CWorld::Spawn`/`KeyValue`, HUD message order from
//! `CBasePlayer::UpdateClientData`), read 2026-12-08; the code is written for this library.
//!
//! State lifetime:
//! - `Game` lives for the process. Map-specific parts (spawn points) are reset by
//!   `server_deactivate` and when a new `worldspawn` arrives.
//! - Per-player state is reset at `client_connect` and `client_put_in_server`, and cleared at
//!   `client_disconnect`, so a reconnect or a map change starts clean.
//! - The movement state is separate (`movement.rs`) and lives for the process, as ReGameDLL's
//!   statics do.

use core::ffi::CStr;

use csrs_abi::consts::*;
use csrs_abi::{EntVars, Vec3};

use crate::engine::{Arg, CvarRef, EdictPtr, Engine};
use crate::msg::{self, MsgIds, USER_MESSAGES, WEAPON_LIST};
use crate::net::{VEC_HULL_MAX, VEC_HULL_MIN, VEC_VIEW};

/// `CONTENTS_LADDER` (`common/const.h`): a ladder brush's `skin`.
const CONTENTS_LADDER: i32 = -16;
/// `WEAPON_SUIT` bit in `entvars_t::weapons`: the client draws the health HUD only with it.
const WEAPON_SUIT_BIT: i32 = 1 << 31;
/// ReGameDLL's speed for a living player with no active item (`CBasePlayer::ResetMaxSpeed`).
const MAXSPEED_NO_ITEM: f32 = 240.0;
const TEAM_CT: i32 = 2;
/// The CT player model the client is told to draw (`model` userinfo key).
const CT_MODEL: &CStr = c"gign";

/// Light-style patterns of `CWorld::Spawn` (`dlls/world.cpp:367-409`): style number and pattern.
const LIGHT_STYLES: [(i32, &CStr); 14] = [
    (0, c"m"),
    (1, c"mmnmmommommnonmmonqnmmo"),
    (2, c"abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba"),
    (3, c"mmmmmaaaaammmmmaaaaaabcdefgabcdefg"),
    (4, c"mamamamamama"),
    (5, c"jklmnopqrstuvwxyzyxwvutsrqponmlkj"),
    (6, c"nmonqnmomnmomomno"),
    (7, c"mmmaaaabcdefgmmmmaaaammmaamm"),
    (8, c"mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa"),
    (9, c"aaaaaaaazzzzzzzz"),
    (10, c"mmamammmmammamamaaamammma"),
    (11, c"abcdefghijklmnopqrrqponmlkjihgfedcba"),
    (12, c"mmnnmmnnnmmnn"),
    (63, c"a"),
];

/// Engine movement cvars the CS rules set once per map (`CWorld::Spawn`, `dlls/world.cpp:283-285`).
pub const WORLD_MOVEMENT_CVARS: [(&CStr, f32); 3] = [(c"sv_gravity", 800.0), (c"sv_maxspeed", 900.0), (c"sv_stepsize", 18.0)];
/// Engine movement cvars the CS rules hold fixed: set at each round start and put back once a second
/// if changed (`dlls/multiplay_gamerules.cpp:1697-1700`, `:2566-2580`). They reach `PM_Move` and the
/// client's prediction through `movevars_t`.
pub const LOCKED_MOVEMENT_CVARS: [(&CStr, f32); 3] = [(c"sv_accelerate", 5.0), (c"sv_friction", 4.0), (c"sv_stopspeed", 75.0)];

/// Models and sounds the slice needs: the player model, the CT model, and every sound the movement
/// code can play (`csrs-pmove`; the same names ReGameDLL's `ClientPrecache` lists).
const MODELS: [&CStr; 2] = [c"models/player.mdl", c"models/player/gign/gign.mdl"];
const SOUNDS: [&CStr; 47] = [
    c"player/pl_step1.wav", c"player/pl_step2.wav", c"player/pl_step3.wav", c"player/pl_step4.wav",
    c"player/pl_dirt1.wav", c"player/pl_dirt2.wav", c"player/pl_dirt3.wav", c"player/pl_dirt4.wav",
    c"player/pl_duct1.wav", c"player/pl_duct2.wav", c"player/pl_duct3.wav", c"player/pl_duct4.wav",
    c"player/pl_grate1.wav", c"player/pl_grate2.wav", c"player/pl_grate3.wav", c"player/pl_grate4.wav",
    c"player/pl_metal1.wav", c"player/pl_metal2.wav", c"player/pl_metal3.wav", c"player/pl_metal4.wav",
    c"player/pl_slosh1.wav", c"player/pl_slosh2.wav", c"player/pl_slosh3.wav", c"player/pl_slosh4.wav",
    c"player/pl_snow1.wav", c"player/pl_snow2.wav", c"player/pl_snow3.wav", c"player/pl_snow4.wav",
    c"player/pl_snow5.wav", c"player/pl_snow6.wav",
    c"player/pl_tile1.wav", c"player/pl_tile2.wav", c"player/pl_tile3.wav", c"player/pl_tile4.wav", c"player/pl_tile5.wav",
    c"player/pl_swim1.wav", c"player/pl_swim2.wav", c"player/pl_swim3.wav", c"player/pl_swim4.wav",
    c"player/pl_ladder1.wav", c"player/pl_ladder2.wav", c"player/pl_ladder3.wav", c"player/pl_ladder4.wav",
    c"player/pl_wade1.wav", c"player/pl_wade2.wav", c"player/pl_wade3.wav", c"player/pl_wade4.wav",
];

/// The cvars the library registers: the movement inputs ReGameDLL reads (`dlls/game.cpp`, with
/// its defaults and flags) and `mp_timelimit`, which the server image's `server.cfg` sets.
pub struct Cvars {
    pub flymove_method: CvarRef,
    pub stamina_restore_rate: CvarRef,
    pub unduck_method: CvarRef,
    pub freezetime_duck: CvarRef,
    pub freezetime_jump: CvarRef,
    pub jump_height: CvarRef,
    pub autobunnyhopping: CvarRef,
    pub enablebunnyhopping: CvarRef,
}

impl Cvars {
    pub fn register(e: &Engine) -> Cvars {
        e.register_cvar(c"mp_timelimit", c"0", FCVAR_SERVER);
        Cvars {
            flymove_method: e.register_cvar(c"mp_flymove_method", c"0", 0),
            stamina_restore_rate: e.register_cvar(c"mp_stamina_restore_rate", c"0", 0),
            unduck_method: e.register_cvar(c"mp_unduck_method", c"0", 0),
            freezetime_duck: e.register_cvar(c"mp_freezetime_duck", c"1", 0),
            freezetime_jump: e.register_cvar(c"mp_freezetime_jump", c"1", 0),
            jump_height: e.register_cvar(c"mp_jump_height", c"45", FCVAR_SERVER),
            autobunnyhopping: e.register_cvar(c"sv_autobunnyhopping", c"0", 0),
            enablebunnyhopping: e.register_cvar(c"sv_enablebunnyhopping", c"0", 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub origin: Vec3,
    pub angles: Vec3,
}

/// Per-client state, indexed by edict number (1..=maxclients).
#[derive(Clone, Debug, Default)]
pub struct Player {
    pub connected: bool,
    pub in_game: bool,
    /// ResetHUD (and InitHUD the first time) are due at the next think.
    pub init_hud: bool,
    pub game_hud_initialized: bool,
    /// Last values sent, so a message goes out only on change (None = never sent).
    pub sent_health: Option<i32>,
    pub sent_fov: Option<i32>,
    pub sent_no_weapon: bool,
    pub team: i32,
    /// `CmdStart`'s random seed (kept for completeness; nothing in the slice uses it).
    pub random_seed: u32,
}

#[derive(Default)]
pub struct Game {
    pub cvars: Option<Cvars>,
    pub msgs: MsgIds,
    pub msgs_registered: bool,
    pub spots: Vec<Spot>,
    next_spot: usize,
    pub players: Vec<Player>,
    pub max_clients: i32,
    /// Entities `Spawn` accepted on the current map, by kind, for the load report.
    pub kept: usize,
    pub dropped: usize,
    /// Server time of the next check of `LOCKED_MOVEMENT_CVARS` (once a second, as the C rules).
    next_cvar_check: f32,
}

/// What `Spawn` does with a map entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    World,
    SpawnPoint,
    /// A brush entity drawn and solid, but static: doors stay closed, breakables do not break.
    StaticBrush,
    Ladder,
    /// Drawn, not solid (`func_illusionary`).
    Illusionary,
    /// Not kept: triggers, zones, lights, sounds, items and everything else the slice ignores.
    Drop,
}

/// Classifies a map entity by class name and whether it has an inline brush model (`*N`).
pub fn classify(classname: &[u8], brush_model: bool) -> EntityKind {
    match classname {
        b"worldspawn" => EntityKind::World,
        b"info_player_start" | b"info_player_deathmatch" => EntityKind::SpawnPoint,
        b"func_ladder" if brush_model => EntityKind::Ladder,
        b"func_illusionary" if brush_model => EntityKind::Illusionary,
        b"func_buyzone" | b"func_bomb_target" | b"func_hostage_rescue" | b"func_escapezone" | b"func_vip_safetyzone"
        | b"func_water" | b"func_mortar_field" | b"func_friction" | b"func_traincontrols" => EntityKind::Drop,
        c if brush_model && c.starts_with(b"func_") => EntityKind::StaticBrush,
        _ => EntityKind::Drop,
    }
}

/// Parses an entity-lump vector ("x y z"); missing or malformed components are 0, as `atof` gives.
pub fn parse_vec3(s: &[u8]) -> Vec3 {
    let text = String::from_utf8_lossy(s);
    let mut v = [0.0f32; 3];
    for (slot, tok) in v.iter_mut().zip(text.split_whitespace()) {
        *slot = tok.parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(0.0);
    }
    v
}
pub fn parse_f32(s: &[u8]) -> f32 {
    String::from_utf8_lossy(s).trim().parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(0.0)
}
pub fn parse_i32(s: &[u8]) -> i32 {
    let t = String::from_utf8_lossy(s);
    let t = t.trim();
    t.parse::<i32>().unwrap_or_else(|_| t.parse::<f32>().map(|f| f as i32).unwrap_or(0))
}

impl Game {
    fn player_mut(&mut self, index: i32) -> Option<&mut Player> {
        if index < 1 || index > self.max_clients.max(1) {
            return None;
        }
        let i = index as usize;
        if self.players.len() <= i {
            self.players.resize(i + 1, Player::default());
        }
        self.players.get_mut(i)
    }

    pub fn game_init(&mut self, e: &Engine) {
        self.cvars = Some(Cvars::register(e));
        e.server_print("csjs-rs thin game library (S1): join, spawn, walk, jump, duck, basic HUD\n");
        self.check_unsupported_settings(e);
    }

    /// Rejects settings the movement port cannot honour, before they reach `PM_Move`:
    /// `mp_stamina_restore_rate > 0` needs `powf`, deferred by D16. The cvar is reset to 0 with an
    /// error message; `movement.rs` also passes 0 regardless.
    pub fn check_unsupported_settings(&mut self, e: &Engine) {
        if let Some(cv) = &self.cvars {
            let v = cv.stamina_restore_rate.value();
            if v != 0.0 {
                e.error(&format!(
                    "mp_stamina_restore_rate {v} is not supported by this game library (needs powf, deferred by D16); reset to 0\n"
                ));
                e.cvar_set_float(c"mp_stamina_restore_rate", 0.0);
            }
        }
    }

    /// `StartFrame`: the once-a-second checks of the C rules' periodic think, reduced to the slice:
    /// the locked movement cvars and the unsupported settings.
    pub fn start_frame(&mut self, e: &Engine) {
        let now = e.time();
        if now < self.next_cvar_check && now + 2.0 > self.next_cvar_check {
            return;
        }
        self.next_cvar_check = now + 1.0;
        for (name, value) in LOCKED_MOVEMENT_CVARS {
            if e.cvar_get_float(name) != value {
                e.cvar_set_float(name, value);
            }
        }
        self.check_unsupported_settings(e);
    }

    /// `KeyValue`. Returns true when the key was handled.
    pub fn key_value(&mut self, e: &Engine, ent: EdictPtr, class: &[u8], key: &[u8], value: &[u8]) -> bool {
        match key {
            b"classname" => {
                let s = e.alloc_string(value);
                ent.write(|v| v.classname = s);
                true
            }
            b"origin" => {
                ent.write(|v| v.origin = parse_vec3(value));
                true
            }
            b"angles" => {
                ent.write(|v| v.angles = parse_vec3(value));
                true
            }
            b"model" => {
                let s = e.alloc_string(value);
                ent.write(|v| v.model = s);
                true
            }
            b"rendermode" => {
                ent.write(|v| v.rendermode = parse_i32(value));
                true
            }
            b"renderamt" => {
                ent.write(|v| v.renderamt = parse_f32(value));
                true
            }
            b"renderfx" => {
                ent.write(|v| v.renderfx = parse_i32(value));
                true
            }
            b"rendercolor" => {
                ent.write(|v| v.rendercolor = parse_vec3(value));
                true
            }
            b"spawnflags" => {
                ent.write(|v| v.spawnflags = parse_i32(value));
                true
            }
            b"skyname" if class == b"worldspawn" => {
                e.cvar_set_string(c"sv_skyname", &String::from_utf8_lossy(value));
                true
            }
            b"MaxRange" if class == b"worldspawn" => {
                ent.write(|v| v.speed = parse_f32(value));
                true
            }
            _ => false,
        }
    }

    /// `Spawn`: 0 keeps the entity, -1 lets the engine free it.
    pub fn spawn(&mut self, e: &Engine, ent: EdictPtr) -> i32 {
        let classname = e.string(ent.read(|v| v.classname));
        let model = e.string(ent.read(|v| v.model));
        let kind = classify(&classname, model.first() == Some(&b'*'));
        match kind {
            EntityKind::World => {
                self.world_spawn(e, ent);
                return 0;
            }
            EntityKind::SpawnPoint => {
                // Only counter-terrorist starts are used: every player joins as CT.
                if classname == b"info_player_start" {
                    let (origin, angles) = ent.read(|v| (v.origin, v.angles));
                    self.spots.push(Spot { origin, angles });
                }
            }
            EntityKind::StaticBrush => {
                ent.write(|v| {
                    v.movetype = MOVETYPE_PUSH;
                    v.solid = SOLID_BSP;
                });
                e.set_model_pooled(ent, ent.read(|v| v.model));
            }
            EntityKind::Ladder => {
                ent.write(|v| {
                    v.movetype = MOVETYPE_PUSH;
                    v.solid = SOLID_NOT;
                    v.skin = CONTENTS_LADDER;
                    v.effects |= EF_NODRAW;
                });
                e.set_model_pooled(ent, ent.read(|v| v.model));
            }
            EntityKind::Illusionary => {
                ent.write(|v| {
                    v.movetype = MOVETYPE_NONE;
                    v.solid = SOLID_NOT;
                });
                e.set_model_pooled(ent, ent.read(|v| v.model));
            }
            EntityKind::Drop => {}
        }
        if matches!(kind, EntityKind::StaticBrush | EntityKind::Ladder | EntityKind::Illusionary) {
            self.kept += 1;
            0
        } else {
            self.dropped += 1;
            -1
        }
    }

    fn world_spawn(&mut self, e: &Engine, world: EdictPtr) {
        self.spots.clear();
        self.next_spot = 0;
        self.kept = 0;
        self.dropped = 0;
        for m in MODELS {
            e.precache_model(m);
        }
        for s in SOUNDS {
            e.precache_sound(s);
        }
        for (style, pattern) in LIGHT_STYLES {
            e.light_style(style, pattern);
        }
        for (name, value) in WORLD_MOVEMENT_CVARS {
            e.cvar_set_float(name, value);
        }
        self.next_cvar_check = 0.0;
        let range = world.read(|v| v.speed);
        e.cvar_set_float(c"sv_zmax", if range > 0.0 { range } else { 4096.0 });
    }

    /// `ServerActivate`: user messages once per process (ids then stay fixed, as with ReGameDLL),
    /// the weapon list into this map's signon data.
    pub fn server_activate(&mut self, e: &Engine, edict_count: i32, max_clients: i32) {
        self.max_clients = max_clients.clamp(0, MAX_CLIENTS as i32);
        self.players = vec![Player::default(); self.max_clients as usize + 1];
        if !self.msgs_registered {
            let ids: Vec<i32> = USER_MESSAGES.iter().map(|(name, size)| e.reg_user_msg(name, *size)).collect();
            self.msgs = MsgIds::from_registered(&ids);
            self.msgs_registered = true;
        }
        for w in &WEAPON_LIST {
            e.message(MSG_INIT, self.msgs.weapon_list, None, &msg::weapon_list(w));
        }
        self.check_unsupported_settings(e);
        e.server_print(&format!(
            "csjs-rs: map ready: {} entities kept, {} dropped, {} spawn points, {edict_count} edicts, {max_clients} clients\n",
            self.kept,
            self.dropped,
            self.spots.len()
        ));
    }

    pub fn server_deactivate(&mut self) {
        self.spots.clear();
        self.next_spot = 0;
        for p in self.players.iter_mut() {
            *p = Player::default();
        }
    }

    pub fn client_connect(&mut self, ent: EdictPtr) -> bool {
        match self.player_mut(ent.index()) {
            Some(p) => {
                *p = Player { connected: true, ..Player::default() };
                true
            }
            None => false,
        }
    }

    pub fn client_disconnect(&mut self, ent: EdictPtr) {
        if let Some(p) = self.player_mut(ent.index()) {
            *p = Player::default();
        }
        ent.write(|v| {
            v.solid = SOLID_NOT;
            v.takedamage = 0.0;
            v.effects |= EF_NODRAW;
        });
    }

    pub fn client_put_in_server(&mut self, e: &Engine, ent: EdictPtr) {
        let idx = ent.index();
        if self.player_mut(idx).is_none() {
            e.error(&format!("ClientPutInServer: edict {idx} is not a client slot\n"));
            return;
        }
        let s = e.alloc_string(b"player");
        ent.write(|v| v.classname = s);
        // As ReGameDLL: the newcomer is announced as unassigned, then joins a team.
        e.message(MSG_ALL, self.msgs.score_info, None, &msg::score_info(idx, 0, 0, 0));
        e.message(MSG_ALL, self.msgs.team_info, None, &msg::team_info(idx, "UNASSIGNED"));
        self.spawn_player(e, ent);
        e.set_client_key_value(ent, c"model", CT_MODEL);
        e.message(MSG_ALL, self.msgs.team_info, None, &msg::team_info(idx, "CT"));
        e.message(MSG_ALL, self.msgs.score_info, None, &msg::score_info(idx, 0, 0, TEAM_CT));
        if let Some(p) = self.player_mut(idx) {
            p.connected = true;
            p.in_game = true;
            p.team = TEAM_CT;
        }
    }

    /// Picks a spawn point: the next one in turn that no other player is standing on.
    fn pick_spot(&mut self, e: &Engine, me: i32) -> Spot {
        if self.spots.is_empty() {
            e.warning("no info_player_start on this map: spawning at the origin\n");
            return Spot { origin: [0.0, 0.0, 0.0], angles: [0.0; 3] };
        }
        let taken: Vec<Vec3> = (1..=self.max_clients)
            .filter(|&i| i != me && self.players.get(i as usize).is_some_and(|p| p.in_game))
            .filter_map(|i| e.edict_of_index(i).map(|o| o.read(|v| v.origin)))
            .collect();
        let occupied = |spot: &Spot| {
            taken.iter().any(|o| {
                let d = [o[0] - spot.origin[0], o[1] - spot.origin[1], o[2] - spot.origin[2]];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < 64.0 * 64.0
            })
        };
        let n = self.spots.len();
        for k in 0..n {
            let i = (self.next_spot + k) % n;
            if !occupied(&self.spots[i]) {
                self.next_spot = (i + 1) % n;
                return self.spots[i];
            }
        }
        let s = self.spots[self.next_spot % n];
        self.next_spot = (self.next_spot + 1) % n;
        s
    }

    /// The fields of `CBasePlayer::Spawn` that matter for a player without weapons.
    pub fn spawn_player(&mut self, e: &Engine, ent: EdictPtr) {
        let spot = self.pick_spot(e, ent.index());
        let time = e.time();
        ent.write(|v: &mut EntVars| {
            v.health = 100.0;
            v.max_health = 100.0;
            v.armorvalue = 0.0;
            v.takedamage = DAMAGE_AIM;
            v.solid = SOLID_SLIDEBOX;
            v.movetype = MOVETYPE_WALK;
            v.flags = FL_CLIENT | (v.flags & FL_FAKECLIENT);
            v.air_finished = time + 12.0;
            v.dmg = 2.0;
            v.effects = 0;
            v.deadflag = DEAD_NO;
            v.dmg_take = 0.0;
            v.dmg_save = 0.0;
            v.friction = 1.0;
            v.gravity = 1.0;
            v.fov = 90.0;
            v.view_ofs = VEC_VIEW;
            v.angles = spot.angles;
            v.v_angle = [0.0; 3];
            v.velocity = [0.0; 3];
            v.basevelocity = [0.0; 3];
            v.punchangle = [0.0; 3];
            v.fixangle = 1;
            v.weapons = WEAPON_SUIT_BIT;
            v.iuser1 = 0;
            v.iuser2 = 0;
            v.iuser3 = 0;
            v.bInDuck = 0;
            v.flDuckTime = 0;
            v.groundentity = core::ptr::null_mut();
            v.framerate = 1.0;
        });
        e.set_model(ent, MODELS[0]);
        e.set_size(ent, VEC_HULL_MIN, VEC_HULL_MAX);
        e.set_origin(ent, [spot.origin[0], spot.origin[1], spot.origin[2] + 1.0]);
        e.set_client_maxspeed(ent, MAXSPEED_NO_ITEM);
        if let Some(p) = self.player_mut(ent.index()) {
            p.init_hud = true;
            p.sent_health = None;
            p.sent_fov = None;
            p.sent_no_weapon = false;
        }
    }

    /// `PlayerPreThink`: the HUD messages, in the order of `CBasePlayer::UpdateClientData`.
    pub fn player_pre_think(&mut self, e: &Engine, ent: EdictPtr) {
        let idx = ent.index();
        let ids = self.msgs;
        let others: Vec<(i32, i32)> = (1..=self.max_clients)
            .filter_map(|i| self.players.get(i as usize).filter(|p| p.in_game).map(|p| (i, p.team)))
            .collect();
        let Some(p) = self.player_mut(idx) else { return };
        if !p.in_game {
            return;
        }
        if p.init_hud {
            p.init_hud = false;
            e.message(MSG_ONE, ids.reset_hud, Some(ent), &[]);
            if !p.game_hud_initialized {
                p.game_hud_initialized = true;
                e.message(MSG_ONE, ids.init_hud, Some(ent), &[]);
                // The game rules' InitHUD: tell the newcomer about everyone already playing.
                for (i, team) in others {
                    let name = if team == TEAM_CT { "CT" } else { "UNASSIGNED" };
                    e.message(MSG_ONE, ids.score_info, Some(ent), &msg::score_info(i, 0, 0, team));
                    e.message(MSG_ONE, ids.team_info, Some(ent), &msg::team_info(i, name));
                }
            }
        }
        let (health, fov) = ent.read(|v| (v.health, v.fov));
        let hp = msg::health(health);
        let hp_byte = match hp.first() {
            Some(Arg::Byte(b)) => *b,
            _ => 0,
        };
        if p.sent_health != Some(hp_byte) {
            p.sent_health = Some(hp_byte);
            e.message(MSG_ONE, ids.health, Some(ent), &hp);
        }
        let fov = fov as i32;
        if p.sent_fov != Some(fov) {
            p.sent_fov = Some(fov);
            e.message(MSG_ONE, ids.set_fov, Some(ent), &msg::set_fov(fov));
        }
        if !p.sent_no_weapon {
            p.sent_no_weapon = true;
            e.message(MSG_ONE, ids.cur_weapon, Some(ent), &msg::cur_weapon_none());
        }
    }

    pub fn cmd_start(&mut self, ent: EdictPtr, seed: u32) {
        if let Some(p) = self.player_mut(ent.index()) {
            p.random_seed = seed;
        }
    }

    /// Whether the client in this slot is in the game (spawned by `ClientPutInServer`).
    pub fn in_game(&self, index: i32) -> bool {
        index >= 1 && self.players.get(index as usize).is_some_and(|p| p.in_game)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_entities() {
        assert_eq!(classify(b"worldspawn", false), EntityKind::World);
        assert_eq!(classify(b"info_player_start", false), EntityKind::SpawnPoint);
        assert_eq!(classify(b"func_wall", true), EntityKind::StaticBrush);
        assert_eq!(classify(b"func_door_rotating", true), EntityKind::StaticBrush);
        assert_eq!(classify(b"func_ladder", true), EntityKind::Ladder);
        assert_eq!(classify(b"func_illusionary", true), EntityKind::Illusionary);
        assert_eq!(classify(b"func_buyzone", true), EntityKind::Drop);
        assert_eq!(classify(b"trigger_multiple", true), EntityKind::Drop);
        assert_eq!(classify(b"func_wall", false), EntityKind::Drop, "a func_ without a brush model is dropped");
        assert_eq!(classify(b"light", false), EntityKind::Drop);
        assert_eq!(classify(b"", false), EntityKind::Drop);
    }

    #[test]
    fn parse_numbers_never_fail() {
        assert_eq!(parse_vec3(b"1 -2.5 3e1"), [1.0, -2.5, 30.0]);
        assert_eq!(parse_vec3(b"1"), [1.0, 0.0, 0.0]);
        assert_eq!(parse_vec3(b"x y z w"), [0.0; 3]);
        assert_eq!(parse_vec3(b"nan inf 1"), [0.0, 0.0, 1.0]);
        assert_eq!(parse_vec3(&[0xff, 0xfe]), [0.0; 3]);
        assert_eq!(parse_i32(b" 4 "), 4);
        assert_eq!(parse_i32(b"2.9"), 2);
        assert_eq!(parse_i32(b"junk"), 0);
        assert_eq!(parse_f32(b"255"), 255.0);
    }

    #[test]
    fn player_slots_are_bounded() {
        let mut g = Game { max_clients: 4, ..Game::default() };
        assert!(g.player_mut(0).is_none(), "edict 0 is the world");
        assert!(g.player_mut(1).is_some());
        assert!(g.player_mut(4).is_some());
        assert!(g.player_mut(5).is_none());
        assert!(g.player_mut(-3).is_none());
        assert!(!g.in_game(99));
    }
}
