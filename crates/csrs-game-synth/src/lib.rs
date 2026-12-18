// SPDX-License-Identifier: GPL-3.0-or-later
//! A small synthetic game on the native interface (`docs/game-interface.md`, section 14): enough behaviour to drive
//! every engine path of the first slice from a real map's entity lump, and nothing that pretends to be
//! Counter-Strike rules.
//!
//! What it does:
//! - **map entities**: keeps every lump class it knows by prefix; brush entities get their model, size and link;
//!   `light*` without a target name removes itself during its own `Spawn` (as the game library's lights do);
//!   `info_null` asks the engine to free it (`Spawned::Reject`); `synth_unknown*` is a class it does not know;
//! - **worldspawn** precaches, and creates and removes `probes` helper entities inside its `Spawn` (the shape of
//!   ReGameDLL's `UTIL_PrecacheOther`, which the C call log shows reusing one slot with rising serials);
//! - **doors** (`func_door`, `func_door_rotating`) open at a fixed time, wait, close; a blocked door reverses;
//! - **triggers** (`trigger_*`, `func_buyzone`, `func_bomb_target`) count touches;
//! - after activation: a tossed crate and a bouncing crate with the weapon box's [`AbsBoxRule::Offsets`], a crate in
//!   a door's path, a missile that marks itself `FL_KILLME` on impact, a timer that removes itself in `Think`, an
//!   entity that sets `FL_KILLME` in `Think`, and a spawner whose child is created during the frame and thinks in
//!   it;
//! - **one player** walking a fixed command script ([`script`]) through `csrs-pmove` on the engine's movement world.
//!
//! The game's own state is keyed by [`EntityId`]; a lookup checks the serial, and the engine's `entity_freed`
//! notification clears what the engine freed. Every handle the game ever removed is re-checked each frame and must
//! no longer resolve ([`Stats::stale_resolved`]).
#![forbid(unsafe_code)]

pub mod script;

use csrs_game::{AbsBoxRule, BotMove, ClientId, Context, EntFlags, EntityId, ForceType, Game, HullKind, MoveType, PlayerMoveState, Record, Solid, Spawned, TraceOptions, TraceResult, Vec3};

/// `human_hull` (HLSDK `util.h`): a standing player's box.
const HUMAN_HULL: HullKind = HullKind(1);
use csrs_pmove_world::PlayerMover;

/// `EF_NODRAW`.
const EF_NODRAW: i32 = 128;
/// Models the game shows (all in `cstrike/models`).
pub const PLAYER_MODEL: &str = "models/player.mdl";
pub const CT_MODEL: &str = "models/player/gign/gign.mdl";
pub const CRATE_MODEL: &str = "models/w_backpack.mdl";
pub const MISSILE_MODEL: &str = "models/w_hegrenade.mdl";
/// The light styles a Half-Life game sets in worldspawn (the same 14 patterns `csrs-game-thin` sets, as ReGameDLL's
/// `CWorld::Spawn` does): style 0 is the normal light, the others are the flicker and pulse patterns maps name.
/// Without style 0 a client draws every lightmap black (S4 task 5c, the first browser join).
pub const LIGHT_STYLES: [(u8, &str); 14] = [
    (0, "m"),
    (1, "mmnmmommommnonmmonqnmmo"),
    (2, "abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba"),
    (3, "mmmmmaaaaammmmmaaaaaabcdefgabcdefg"),
    (4, "mamamamamama"),
    (5, "jklmnopqrstuvwxyzyxwvutsrqponmlkj"),
    (6, "nmonqnmomnmomomno"),
    (7, "mmmaaaabcdefgmmmmaaaammmaamm"),
    (8, "mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa"),
    (9, "aaaaaaaazzzzzzzz"),
    (10, "mmamammmmammamamaaamammma"),
    (11, "abcdefghijklmnopqrrqponmlkjihgfedcba"),
    (12, "mmnnmmnnnmmnn"),
    (63, "a"),
];
/// The sounds player movement plays.
pub const MOVEMENT_SOUNDS: [&str; 47] = [
    "player/pl_step1.wav", "player/pl_step2.wav", "player/pl_step3.wav", "player/pl_step4.wav",
    "player/pl_dirt1.wav", "player/pl_dirt2.wav", "player/pl_dirt3.wav", "player/pl_dirt4.wav",
    "player/pl_duct1.wav", "player/pl_duct2.wav", "player/pl_duct3.wav", "player/pl_duct4.wav",
    "player/pl_grate1.wav", "player/pl_grate2.wav", "player/pl_grate3.wav", "player/pl_grate4.wav",
    "player/pl_metal1.wav", "player/pl_metal2.wav", "player/pl_metal3.wav", "player/pl_metal4.wav",
    "player/pl_slosh1.wav", "player/pl_slosh2.wav", "player/pl_slosh3.wav", "player/pl_slosh4.wav",
    "player/pl_snow1.wav", "player/pl_snow2.wav", "player/pl_snow3.wav", "player/pl_snow4.wav", "player/pl_snow5.wav", "player/pl_snow6.wav",
    "player/pl_tile1.wav", "player/pl_tile2.wav", "player/pl_tile3.wav", "player/pl_tile4.wav", "player/pl_tile5.wav",
    "player/pl_swim1.wav", "player/pl_swim2.wav", "player/pl_swim3.wav", "player/pl_swim4.wav",
    "player/pl_ladder1.wav", "player/pl_ladder2.wav", "player/pl_ladder3.wav", "player/pl_ladder4.wav",
    "player/pl_wade1.wav", "player/pl_wade2.wav", "player/pl_wade3.wav", "player/pl_wade4.wav",
];
/// The time the doors are first used.
pub const DOOR_USE_TIME: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoorState {
    Closed,
    Opening,
    Open,
    Closing,
}

#[derive(Clone, Debug)]
struct Door {
    rotating: bool,
    /// Closed and open positions (origin for sliding doors, angles for rotating ones).
    pos1: Vec3,
    pos2: Vec3,
    speed: f32,
    wait: f32,
    state: DoorState,
}

#[derive(Clone, Debug)]
enum Class {
    World,
    Start,
    Door(Door),
    Trigger,
    Brush,
    Point,
    Crate,
    Missile,
    Timer { left: u32 },
    KillMe,
    Spawner { left: u32 },
    Child { born: u64, higher: bool, seen: bool },
    /// Glued to a rotating door (`MOVETYPE_COMPOUND`), so the cross-target runs cover `SV_Physics_Compound`'s matrix
    /// path and its `atan2f` (`Matrix4x4_ConvertToEntity`; S4-R R7). The yaw it last saw, as bits.
    Hinge { last: u32 },
    Player,
}

#[derive(Clone, Debug)]
struct Ent {
    id: EntityId,
    class: Class,
    /// The lump keys this game reads (the rest it ignores, as the C game ignores unknown keys).
    speed: f32,
    wait: f32,
    lip: f32,
    distance: f32,
}

/// Counters the tests and the cross-target runs compare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub created: u32,
    pub unknown: u32,
    pub spawned: u32,
    pub rejected: u32,
    pub removed_in_spawn: u32,
    pub probes_removed: u32,
    pub thinks: u32,
    pub touches: u32,
    pub trigger_touches: u32,
    pub blocked: u32,
    pub door_moves: u32,
    pub freed_notes: u32,
    pub self_removed: u32,
    /// Children created in a `Think` at a higher slot than their creator that thought in the same frame, and at a
    /// lower (reused) slot that thought in the next frame: the slot loop's order, as in C.
    pub child_same_frame: u32,
    pub child_next_frame: u32,
    /// A child that thought at any other time: must stay 0.
    pub child_order_violations: u32,
    pub move_errors: u32,
    pub frames: u64,
    /// Handles the game removed or was told were freed that later resolved again: must stay 0.
    pub stale_resolved: u32,
    /// A notification for a handle already notified, or one the game removed itself (the engine must not tell
    /// the game about its own removals, R5): must stay 0. Notifications for slots the game never used (empty
    /// client slots at a map change) are normal.
    pub double_freed: u32,
    /// Thinks in which a hinge's angles had changed since the last one: the door turned it.
    pub hinge_turns: u32,
}

/// The synthetic game.
#[derive(Debug)]
pub struct Synth {
    ents: Vec<Option<Ent>>,
    pub stats: Stats,
    /// What the game saw, in order (event names and entity handles only), for the order tests.
    pub trace: Vec<String>,
    pub trace_enabled: bool,
    /// How many helper entities worldspawn creates and removes in its `Spawn`.
    pub probes: u32,
    mover: PlayerMover,
    doors_used: bool,
    spawn_point: Option<(Vec3, Vec3)>,
    /// Every spawn point, `info_player_start` then `info_player_deathmatch`, each in map order; clients are placed
    /// at them in turn (S4-CF: with one point for all, the second client spawned inside the first and neither could
    /// move). The first client gets the first `info_player_start`, as before.
    starts: Vec<(Vec3, Vec3)>,
    deathmatch_starts: Vec<(Vec3, Vec3)>,
    next_spawn: usize,
    gone: Vec<EntityId>,
    /// Files worldspawn forces unmodified (`ForceUnmodified`), after its precaches: kind, box, path.
    pub forced: Vec<(ForceType, Option<Vec3>, Option<Vec3>, String)>,
    /// When on, every player's origin as each client's command sees it, at `PlayerPreThink` and `PlayerPostThink`
    /// (S4-R R3: the lag-compensation tests): (post, moving client, origin of each client's player or `None`).
    pub record_origins: bool,
    pub origins_seen: Vec<(bool, ClientId, Vec<Option<Vec3>>)>,
    /// This game's bot and the command it runs each frame, by the bot-command contract (S4-R R9). A game knows its
    /// bots from its own list, as ReGameDLL's bot manager does (`Spawn` clears `FL_FAKECLIENT`, `player.cpp:5795`).
    pub bot_move: Option<(ClientId, BotMove)>,
}

impl Default for Synth {
    fn default() -> Self {
        Synth {
            ents: Vec::new(),
            stats: Stats::default(),
            trace: Vec::new(),
            trace_enabled: false,
            probes: 4,
            mover: PlayerMover::default(),
            doors_used: false,
            spawn_point: None,
            starts: Vec::new(),
            deathmatch_starts: Vec::new(),
            next_spawn: 0,
            gone: Vec::new(),
            forced: Vec::new(),
            record_origins: false,
            origins_seen: Vec::new(),
            bot_move: None,
        }
    }
}

fn parse_vec(s: &str) -> Vec3 {
    let mut v = [0.0f32; 3];
    for (d, t) in v.iter_mut().zip(s.split_ascii_whitespace()) {
        *d = t.parse().unwrap_or(0.0);
    }
    v
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn length(a: Vec3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// `AngleVectors`' forward vector, with `csrs-math`'s single-precision sine and cosine (the same bits on every
/// target; the platform `sinf` is not).
fn forward(angles: Vec3) -> Vec3 {
    let rad = core::f32::consts::PI / 180.0;
    let (sp, cp) = csrs_math::sincosf(angles[0] * rad);
    let (sy, cy) = csrs_math::sincosf(angles[1] * rad);
    [cp * cy, cp * sy, -sp]
}

impl Synth {
    fn record_origins<C: Context>(&mut self, cx: &mut C, post: bool, c: ClientId) {
        if self.record_origins {
            let origins = (0..cx.max_clients()).map(|k| cx.client_entity(ClientId(k)).and_then(|e| cx.ent(e)).map(|r| r.origin())).collect();
            self.origins_seen.push((post, c, origins));
        }
    }

    fn note(&mut self, s: impl FnOnce() -> String) {
        if self.trace_enabled {
            self.trace.push(s());
        }
    }

    fn slot(&self, e: EntityId) -> Option<&Ent> {
        self.ents.get(usize::from(e.index()))?.as_ref().filter(|x| x.id == e)
    }

    fn slot_mut(&mut self, e: EntityId) -> Option<&mut Ent> {
        self.ents.get_mut(usize::from(e.index()))?.as_mut().filter(|x| x.id == e)
    }

    fn insert(&mut self, e: EntityId, class: Class) {
        let i = usize::from(e.index());
        if self.ents.len() <= i {
            self.ents.resize(i + 1, None);
        }
        self.ents[i] = Some(Ent { id: e, class, speed: 0.0, wait: 0.0, lip: 0.0, distance: 0.0 });
    }

    /// Removes an entity the game decided to remove: the engine frees it now and sends no notification (R5).
    fn remove<C: Context>(&mut self, cx: &mut C, e: EntityId) {
        if cx.remove(e).is_ok() {
            if let Some(slot) = self.ents.get_mut(usize::from(e.index())) {
                if slot.as_ref().is_some_and(|x| x.id == e) {
                    *slot = None;
                }
            }
            self.gone.push(e);
        }
    }

    /// The game's private state for tests: how many entities it tracks.
    pub fn tracked(&self) -> usize {
        self.ents.iter().flatten().count()
    }

    /// A hash of the game's own state (its counters and door states), for the cross-target comparison.
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut put = |v: u64| {
            for b in v.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let s = &self.stats;
        for v in [s.created, s.unknown, s.spawned, s.rejected, s.removed_in_spawn, s.probes_removed, s.thinks, s.touches, s.trigger_touches, s.blocked, s.door_moves, s.freed_notes, s.self_removed, s.child_same_frame, s.child_next_frame, s.child_order_violations, s.move_errors, s.stale_resolved, s.double_freed] {
            put(u64::from(v));
        }
        put(s.frames);
        for e in self.ents.iter().flatten() {
            put(u64::from(e.id.index()) << 32 | u64::from(e.id.serial()));
            if let Class::Door(d) = &e.class {
                put(d.state as u64);
            }
        }
        h
    }

    fn door_move<C: Context>(&mut self, cx: &mut C, e: EntityId, opening: bool) {
        let Some(Ent { class: Class::Door(d), .. }) = self.slot_mut(e) else { return };
        d.state = if opening { DoorState::Opening } else { DoorState::Closing };
        let (rotating, dest, speed) = (d.rotating, if opening { d.pos2 } else { d.pos1 }, d.speed);
        self.stats.door_moves += 1;
        let Some(r) = cx.ent_mut(e) else { return };
        let from = if rotating { r.angles() } else { r.origin() };
        let delta = sub(dest, from);
        let len = length(delta);
        let travel = if speed > 0.0 { len / speed } else { 0.0 };
        if travel <= 0.0 {
            r.set_nextthink(r.ltime() + 0.1);
            return;
        }
        let v = scale(delta, 1.0 / travel);
        if rotating {
            r.set_avelocity(v);
        } else {
            r.set_velocity(v);
        }
        r.set_nextthink(r.ltime() + travel);
    }

    fn door_arrive<C: Context>(&mut self, cx: &mut C, e: EntityId) {
        let Some(Ent { class: Class::Door(d), .. }) = self.slot_mut(e) else { return };
        let (rotating, state, wait) = (d.rotating, d.state, d.wait);
        let (pos, next) = match state {
            DoorState::Opening => (d.pos2, DoorState::Open),
            DoorState::Closing => (d.pos1, DoorState::Closed),
            DoorState::Open => {
                self.door_move(cx, e, false);
                return;
            }
            DoorState::Closed => return,
        };
        d.state = next;
        if rotating {
            if let Some(r) = cx.ent_mut(e) {
                r.set_avelocity([0.0; 3]);
                r.set_angles(pos);
            }
            cx.link(e);
        } else {
            if let Some(r) = cx.ent_mut(e) {
                r.set_velocity([0.0; 3]);
            }
            cx.set_origin(e, pos);
        }
        if next == DoorState::Open && wait >= 0.0 {
            if let Some(r) = cx.ent_mut(e) {
                r.set_nextthink(r.ltime() + wait);
            }
        }
    }

    fn brush<C: Context>(cx: &mut C, e: EntityId, solid: Solid, movetype: MoveType) {
        let model = cx.ent(e).map(|r| cx.string(r.model()).into_owned()).unwrap_or_default();
        if let Some(r) = cx.ent_mut(e) {
            r.set_solid(solid);
            r.set_movetype(movetype);
        }
        let origin = cx.ent(e).map_or([0.0; 3], |r| r.origin());
        if !model.is_empty() {
            let _ = cx.set_model(e, &model);
        }
        cx.set_origin(e, origin);
    }

    /// The next spawn point in turn that a standing player fits at (a player-hull trace there does not start in
    /// solid: the world, another player, or one of the props `activate` drops near the first point); if none does,
    /// the next in turn anyway. With no points, the first `info_player_start` or the origin.
    fn next_spawn_point<C: Context>(&mut self, cx: &mut C) -> (Vec3, Vec3) {
        let points: Vec<(Vec3, Vec3)> = self.starts.iter().chain(&self.deathmatch_starts).copied().collect();
        if points.is_empty() {
            return self.spawn_point.unwrap_or(([0.0; 3], [0.0; 3]));
        }
        let first = self.next_spawn % points.len();
        let mut pick = first;
        for step in 0..points.len() {
            let k = (first + step) % points.len();
            let at = add(points[k].0, [0.0, 0.0, 1.0]);
            if !cx.trace_hull(at, at, HUMAN_HULL, TraceOptions::default()).start_solid {
                pick = k;
                break;
            }
        }
        self.next_spawn = pick + 1;
        points[pick]
    }

    fn spawn_crate<C: Context>(&mut self, cx: &mut C, origin: Vec3, movetype: MoveType, velocity: Vec3) -> Option<EntityId> {
        let e = cx.create().ok()?;
        let cls = cx.alloc_string("synth_crate");
        if let Some(r) = cx.ent_mut(e) {
            r.set_classname(cls);
            r.set_solid(Solid::BBOX);
            r.set_movetype(movetype);
            r.set_velocity(velocity);
            r.set_abs_box_rule(AbsBoxRule::Offsets { mins: [-24.0, -24.0, 0.0], maxs: [24.0, 24.0, 16.0] });
            if movetype == MoveType::BOUNCE {
                r.set_friction(0.5);
                r.set_gravity(0.5);
            }
        }
        let _ = cx.set_model(e, CRATE_MODEL);
        cx.set_size(e, [-16.0, -16.0, 0.0], [16.0, 16.0, 16.0]);
        cx.set_origin(e, origin);
        self.insert(e, Class::Crate);
        Some(e)
    }

    fn spawn_helper<C: Context>(&mut self, cx: &mut C, class: &str, c: Class, origin: Vec3, think_in: f64) -> Option<EntityId> {
        let e = cx.create().ok()?;
        let cls = cx.alloc_string(class);
        let t = (cx.time() + think_in) as f32;
        if let Some(r) = cx.ent_mut(e) {
            r.set_classname(cls);
            r.set_nextthink(t);
        }
        cx.set_origin(e, origin);
        self.insert(e, c);
        Some(e)
    }
}

impl<C: Context> Game<C> for Synth {
    fn create(&mut self, _cx: &mut C, e: EntityId, classname: &str) -> bool {
        self.note(|| format!("create {e} {classname}"));
        if classname.starts_with("synth_unknown") {
            self.stats.unknown += 1;
            return false;
        }
        let class = match classname {
            "worldspawn" => Class::World,
            "info_player_start" | "info_player_deathmatch" => Class::Start,
            "func_door" | "func_door_rotating" => Class::Door(Door { rotating: classname == "func_door_rotating", pos1: [0.0; 3], pos2: [0.0; 3], speed: 100.0, wait: 3.0, state: DoorState::Closed }),
            c if c.starts_with("trigger_") || c == "func_buyzone" || c == "func_bomb_target" || c == "func_hostage_rescue" => Class::Trigger,
            c if c.starts_with("func_") => Class::Brush,
            _ => Class::Point,
        };
        self.insert(e, class);
        self.stats.created += 1;
        true
    }

    fn key_value(&mut self, cx: &mut C, e: EntityId, key: &str, value: &str) -> bool {
        let num = || value.trim().parse::<f32>().unwrap_or(0.0);
        let handled = match key {
            "origin" | "angles" => {
                let v = parse_vec(value);
                if let Some(r) = cx.ent_mut(e) {
                    if key == "origin" {
                        r.set_origin(v);
                    } else {
                        r.set_angles(v);
                    }
                }
                true
            }
            // `message` is an entvars string (`EntvarsKeyvalue` in the game library); for the world it is the map's
            // title, which the engine sends in `svc_serverdata`.
            "model" | "targetname" | "target" | "message" => {
                let s = cx.alloc_string(value);
                if let Some(r) = cx.ent_mut(e) {
                    match key {
                        "model" => r.set_model_name(s),
                        "targetname" => r.set_targetname(s),
                        "message" => r.set_message(s),
                        _ => r.set_target(s),
                    }
                }
                true
            }
            "spawnflags" | "skin" | "rendermode" => {
                let v = value.trim().parse::<i32>().unwrap_or(0);
                if let Some(r) = cx.ent_mut(e) {
                    match key {
                        "spawnflags" => r.set_spawnflags(v),
                        "skin" => r.set_skin(v),
                        _ => r.set_rendermode(v),
                    }
                }
                true
            }
            "speed" | "wait" | "lip" | "distance" => {
                let v = num();
                if let Some(s) = self.slot_mut(e) {
                    match key {
                        "speed" => s.speed = v,
                        "wait" => s.wait = v,
                        "lip" => s.lip = v,
                        _ => s.distance = v,
                    }
                }
                true
            }
            _ => false,
        };
        handled
    }

    fn spawn(&mut self, cx: &mut C, e: EntityId) -> Spawned {
        self.note(|| format!("spawn {e}"));
        let Some(ent) = self.slot(e).cloned() else { return Spawned::Reject };
        self.stats.spawned += 1;
        let classname = cx.ent(e).map(|r| cx.string(r.classname()).into_owned()).unwrap_or_default();
        match ent.class {
            Class::World => {
                for s in ["doors/doormove1.wav", "doors/doorstop1.wav"] {
                    let _ = cx.precache_sound(s);
                }
                // Every sound the movement code can start (`csrs-pmove`'s footsteps, ladders, water), as a game that
                // runs it must precache them (ReGameDLL's `ClientPrecache` lists the same names).
                for s in MOVEMENT_SOUNDS {
                    let _ = cx.precache_sound(s);
                }
                for (style, pattern) in LIGHT_STYLES {
                    cx.light_style(style, pattern);
                }
                for (kind, mins, maxs, path) in &self.forced {
                    cx.force_unmodified(*kind, *mins, *maxs, path);
                }
                // Real Counter-Strike files, so a browser client that joins finds every resource it is told is
                // required (S4 task 5c): the player model (the engine's baselines look it up by name), a CT model,
                // and two item models for the crates and the missile.
                for m in [PLAYER_MODEL, CT_MODEL, CRATE_MODEL, MISSILE_MODEL] {
                    let _ = cx.precache_model(m);
                }
                // UTIL_PrecacheOther's shape: create, precache, remove, all inside this Spawn.
                for _ in 0..self.probes {
                    let Ok(p) = cx.create() else { break };
                    let cls = cx.alloc_string("synth_probe");
                    if let Some(r) = cx.ent_mut(p) {
                        r.set_classname(cls);
                    }
                    self.note(|| format!("probe {p}"));
                    if cx.remove(p).is_ok() {
                        self.gone.push(p);
                        self.stats.probes_removed += 1;
                    }
                }
            }
            Class::Start => {
                let r = cx.ent(e);
                let point = r.map(|r| (r.origin(), r.angles()));
                if self.spawn_point.is_none() && classname == "info_player_start" {
                    self.spawn_point = point;
                }
                if let Some(p) = point {
                    if classname == "info_player_start" {
                        self.starts.push(p);
                    } else {
                        self.deathmatch_starts.push(p);
                    }
                }
            }
            Class::Door(mut d) => {
                let angles = cx.ent(e).map_or([0.0; 3], |r| r.angles());
                Self::brush(cx, e, Solid::BSP, MoveType::PUSH);
                if ent.speed > 0.0 {
                    d.speed = ent.speed;
                }
                if ent.wait != 0.0 {
                    d.wait = ent.wait;
                }
                let r = cx.ent(e);
                let (origin, size, flags) = r.map_or(([0.0; 3], [0.0; 3], 0), |r| (r.origin(), r.size(), r.spawnflags()));
                if d.rotating {
                    // SF_DOOR_ROTATE_Z (64) and _X (128); the default axis is yaw.
                    let axis = if flags & 64 != 0 {
                        [0.0, 0.0, 1.0]
                    } else if flags & 128 != 0 {
                        [1.0, 0.0, 0.0]
                    } else {
                        [0.0, 1.0, 0.0]
                    };
                    let dist = if ent.distance != 0.0 { ent.distance } else { 90.0 };
                    d.pos1 = angles;
                    d.pos2 = add(angles, scale(axis, dist));
                } else {
                    // SetMovedir: the converted "angle" keys (-90 pitch up, 90 down) give the same forward vector.
                    let dir = forward(angles);
                    if let Some(r) = cx.ent_mut(e) {
                        r.set_movedir(dir);
                        r.set_angles([0.0; 3]);
                    }
                    let travel = dir[0].abs() * size[0] + dir[1].abs() * size[1] + dir[2].abs() * size[2] - ent.lip;
                    d.pos1 = origin;
                    d.pos2 = add(origin, scale(dir, travel));
                }
                let rotating = d.rotating;
                if let Some(s) = self.slot_mut(e) {
                    s.class = Class::Door(d);
                }
                if rotating {
                    // A point 32 units out from the door's origin along x, carried round as the door turns.
                    if let Some(h) = self.spawn_helper(cx, "synth_hinge", Class::Hinge { last: 0 }, add(origin, [32.0, 0.0, 0.0]), 0.1) {
                        if let Some(r) = cx.ent_mut(h) {
                            r.set_solid(Solid::NOT);
                            r.set_movetype(MoveType::COMPOUND);
                            r.set_aiment(Some(e));
                            r.set_effects(r.effects() | EF_NODRAW);
                        }
                    }
                }
            }
            Class::Trigger => {
                Self::brush(cx, e, Solid::TRIGGER, MoveType::NONE);
                if let Some(r) = cx.ent_mut(e) {
                    r.set_effects(r.effects() | EF_NODRAW);
                }
            }
            Class::Brush => {
                let (solid, mt) = if classname == "func_illusionary" || classname == "func_water" { (Solid::NOT, MoveType::NONE) } else { (Solid::BSP, MoveType::PUSH) };
                Self::brush(cx, e, solid, mt);
            }
            Class::Point => {
                let has_name = cx.ent(e).is_some_and(|r| !cx.string(r.targetname()).is_empty());
                if classname.starts_with("light") && !has_name {
                    self.note(|| format!("remove-in-spawn {e}"));
                    self.remove(cx, e);
                    self.stats.removed_in_spawn += 1;
                    return Spawned::Keep;
                }
                if classname == "info_null" {
                    self.stats.rejected += 1;
                    if let Some(s) = self.ents.get_mut(usize::from(e.index())) {
                        *s = None;
                    }
                    self.gone.push(e);
                    return Spawned::Reject;
                }
                let o = cx.ent(e).map_or([0.0; 3], |r| r.origin());
                cx.set_origin(e, o);
            }
            _ => {}
        }
        Spawned::Keep
    }

    fn activate(&mut self, cx: &mut C, _max_clients: u8) {
        self.note(|| "activate".into());
        let (o, _) = self.spawn_point.unwrap_or(([0.0; 3], [0.0; 3]));
        let v = [cx.random_float(-40.0, 40.0), cx.random_float(-40.0, 40.0), 120.0];
        self.spawn_crate(cx, add(o, [48.0, 0.0, 40.0]), MoveType::TOSS, v);
        let v = [cx.random_float(150.0, 250.0), cx.random_float(-30.0, 30.0), 300.0];
        self.spawn_crate(cx, add(o, [-48.0, 0.0, 40.0]), MoveType::BOUNCE, v);
        // Task 5c: a stepping monster (falls, then slides with friction while alive) and a pushable that steps the
        // same way, so the cross-target runs cover `SV_Physics_Step` and its water and ground checks.
        if let Some(m) = self.spawn_crate(cx, add(o, [0.0, 48.0, 40.0]), MoveType::STEP, [60.0, 0.0, 0.0]) {
            if let Some(r) = cx.ent_mut(m) {
                r.set_health(20.0);
                r.set_friction(1.0);
            }
        }
        self.spawn_crate(cx, add(o, [0.0, -48.0, 40.0]), MoveType::PUSHSTEP, [0.0, -40.0, 0.0]);
        // A crate just ahead of the first sliding door, in its path.
        let door = self.ents.iter().flatten().find(|x| matches!(&x.class, Class::Door(d) if !d.rotating)).map(|x| x.id);
        if let Some(d) = door {
            if let Some(r) = cx.ent(d) {
                let (lo, hi, dir) = (r.absmin(), r.absmax(), r.movedir());
                let c = scale(add(lo, hi), 0.5);
                let size = sub(hi, lo);
                let ahead = dir[0].abs() * size[0] * 0.5 + dir[1].abs() * size[1] * 0.5 + 24.0;
                let at = [c[0] + dir[0] * ahead, c[1] + dir[1] * ahead, lo[2] + 1.0];
                self.spawn_crate(cx, at, MoveType::TOSS, [0.0; 3]);
            }
        }
        if let Ok(m) = cx.create() {
            let cls = cx.alloc_string("synth_missile");
            let v = [cx.random_float(-300.0, 300.0), cx.random_float(-300.0, 300.0), 50.0];
            if let Some(r) = cx.ent_mut(m) {
                r.set_classname(cls);
                r.set_solid(Solid::BBOX);
                r.set_movetype(MoveType::FLYMISSILE);
                r.set_velocity(v);
            }
            let _ = cx.set_model(m, MISSILE_MODEL);
            cx.set_size(m, [-2.0; 3], [2.0; 3]);
            cx.set_origin(m, add(o, [0.0, 0.0, 48.0]));
            self.insert(m, Class::Missile);
        }
        self.spawn_helper(cx, "synth_timer", Class::Timer { left: 5 }, o, 0.1);
        self.spawn_helper(cx, "synth_killme", Class::KillMe, o, 0.25);
        self.spawn_helper(cx, "synth_spawner", Class::Spawner { left: 2 }, o, 0.3);
    }

    fn start_frame(&mut self, cx: &mut C) {
        self.stats.frames += 1;
        // Every handle the game dropped must stay dead (G4), through slot reuse and map changes.
        for g in &self.gone {
            if cx.resolve(*g) || cx.ent(*g).is_some() {
                self.stats.stale_resolved += 1;
                if self.trace_enabled {
                    self.trace.push(format!("stale {g}"));
                }
            }
        }
        if !self.doors_used && cx.time() >= DOOR_USE_TIME {
            self.doors_used = true;
            let doors: Vec<EntityId> = self.ents.iter().flatten().filter(|x| matches!(x.class, Class::Door(_))).map(|x| x.id).collect();
            for d in doors {
                self.door_move(cx, d, true);
            }
        }
    }

    fn think(&mut self, cx: &mut C, e: EntityId) {
        self.stats.thinks += 1;
        self.note(|| format!("think {e}"));
        let Some(class) = self.slot(e).map(|x| x.class.clone()) else { return };
        match class {
            Class::Door(_) => self.door_arrive(cx, e),
            Class::Timer { left } => {
                if left <= 1 {
                    self.remove(cx, e);
                    self.stats.self_removed += 1;
                } else {
                    if let Some(s) = self.slot_mut(e) {
                        s.class = Class::Timer { left: left - 1 };
                    }
                    let t = (cx.time() + 0.1) as f32;
                    if let Some(r) = cx.ent_mut(e) {
                        r.set_nextthink(t);
                    }
                }
            }
            Class::KillMe => {
                if let Some(r) = cx.ent_mut(e) {
                    r.set_flags(r.flags().with(EntFlags::KILLME));
                }
            }
            Class::Spawner { left } => {
                // A child created during the frame thinks in it if its slot is above the creator's (the slot loop
                // re-reads its bound), and in the next frame if it reused a lower slot.
                let born = self.stats.frames;
                let o = cx.ent(e).map_or([0.0; 3], |r| r.origin());
                if left > 1 {
                    if let Some(s) = self.slot_mut(e) {
                        s.class = Class::Spawner { left: left - 1 };
                    }
                    let t = (cx.time() + 0.1) as f32;
                    if let Some(r) = cx.ent_mut(e) {
                        r.set_nextthink(t);
                    }
                }
                if let Some(c) = self.spawn_helper(cx, "synth_child", Class::Child { born, higher: false, seen: false }, add(o, [0.0, 0.0, 64.0]), 0.0) {
                    if let Some(s) = self.slot_mut(c) {
                        s.class = Class::Child { born, higher: c.index() > e.index(), seen: false };
                    }
                    let t = cx.time() as f32;
                    if let Some(r) = cx.ent_mut(c) {
                        r.set_movetype(MoveType::NOCLIP);
                        r.set_avelocity([0.0, 90.0, 0.0]);
                        r.set_velocity([0.0, 0.0, 8.0]);
                        r.set_nextthink(t);
                    }
                }
            }
            Class::Child { born, higher, seen: false } => {
                let delta = self.stats.frames - born;
                match (higher, delta) {
                    (true, 0) => self.stats.child_same_frame += 1,
                    (false, 1) => self.stats.child_next_frame += 1,
                    _ => self.stats.child_order_violations += 1,
                }
                if let Some(s) = self.slot_mut(e) {
                    s.class = Class::Child { born, higher, seen: true };
                }
            }
            Class::Hinge { last } => {
                let (yaw, t) = (cx.ent(e).map_or(0, |r| r.angles()[1].to_bits()), (cx.time() + 0.1) as f32);
                if yaw != last {
                    self.stats.hinge_turns += 1;
                }
                if let Some(s) = self.slot_mut(e) {
                    s.class = Class::Hinge { last: yaw };
                }
                if let Some(r) = cx.ent_mut(e) {
                    r.set_nextthink(t);
                }
            }
            _ => {}
        }
    }

    fn touch(&mut self, cx: &mut C, e: EntityId, other: EntityId, _contact: &TraceResult) {
        self.note(|| format!("touch {e} {other}"));
        match self.slot(e).map(|x| x.class.clone()) {
            Some(Class::Trigger) => self.stats.trigger_touches += 1,
            Some(Class::Missile) => {
                self.stats.touches += 1;
                if let Some(r) = cx.ent_mut(e) {
                    r.set_flags(r.flags().with(EntFlags::KILLME));
                }
            }
            _ => self.stats.touches += 1,
        }
    }

    fn blocked(&mut self, cx: &mut C, e: EntityId, other: EntityId) {
        self.stats.blocked += 1;
        self.note(|| format!("blocked {e} {other}"));
        if let Some(Ent { class: Class::Door(d), .. }) = self.slot(e) {
            let opening = d.state == DoorState::Closing;
            self.door_move(cx, e, opening);
        }
    }

    fn entity_freed(&mut self, _cx: &mut C, old: EntityId) {
        self.stats.freed_notes += 1;
        self.note(|| format!("freed {old}"));
        if self.gone.contains(&old) {
            self.stats.double_freed += 1;
        }
        if let Some(slot) = self.ents.get_mut(usize::from(old.index())) {
            if slot.as_ref().is_some_and(|x| x.id == old) {
                *slot = None;
            }
        }
        self.gone.push(old);
    }

    fn deactivate(&mut self, _cx: &mut C) {
        self.note(|| "deactivate".into());
        self.doors_used = false;
        self.spawn_point = None;
        self.starts.clear();
        self.deathmatch_starts.clear();
        self.next_spawn = 0;
    }

    fn client_put_in_server(&mut self, cx: &mut C, c: ClientId) {
        let Some(e) = cx.client_entity(c) else { return };
        let (o, a) = self.next_spawn_point(cx);
        let cls = cx.alloc_string("player");
        if let Some(r) = cx.ent_mut(e) {
            r.set_classname(cls);
            r.set_flags(EntFlags::CLIENT);
            r.set_solid(Solid::SLIDEBOX);
            r.set_movetype(MoveType::WALK);
            r.set_health(100.0);
            r.set_takedamage(2.0);
            r.set_maxspeed(250.0);
            r.set_gravity(1.0);
            r.set_friction(1.0);
            r.set_view_ofs([0.0, 0.0, 17.0]);
            r.set_angles(a);
            r.set_v_angle(a);
            // The client keeps its own view angles unless told: `fixangle` 1 makes the next snapshot carry the
            // spawn's facing (`svc_setangle`), as ReGameDLL does when it places a player.
            r.set_fixangle(1);
        }
        // Drawn with the player model; the client picks the skin from the `model` userinfo key.
        let _ = cx.set_model(e, PLAYER_MODEL);
        cx.set_client_key_value(c, "model", "gign");
        cx.set_size(e, [-16.0, -16.0, -36.0], [16.0, 16.0, 36.0]);
        cx.set_origin(e, add(o, [0.0, 0.0, 1.0]));
        self.insert(e, Class::Player);
        // A carried weapon, attached the way ReGameDLL attaches one (`MOVETYPE_FOLLOW`, `aiment` the player, not
        // drawn), so the cross-target runs cover `SV_Physics_Follow`.
        if let Ok(w) = cx.create() {
            let cls = cx.alloc_string("synth_weapon");
            if let Some(r) = cx.ent_mut(w) {
                r.set_classname(cls);
                r.set_solid(Solid::NOT);
                r.set_movetype(MoveType::FOLLOW);
                r.set_aiment(Some(e));
                r.set_effects(128);
            }
            self.insert(w, Class::Point);
        }
    }

    fn bot_commands(&mut self, _cx: &mut C) -> Vec<(ClientId, BotMove)> {
        self.bot_move.into_iter().collect()
    }

    fn pre_think(&mut self, cx: &mut C, c: ClientId) {
        self.record_origins(cx, false, c);
    }

    fn post_think(&mut self, cx: &mut C, c: ClientId) {
        self.record_origins(cx, true, c);
    }

    fn player_move(&mut self, cx: &mut C, _c: ClientId, mv: &mut PlayerMoveState) {
        if let Err(err) = self.mover.run(mv, cx.move_world()) {
            // The move is refused and the state stays as it came in, so report it (`AlertMessage`): the 1st, 10th,
            // 100th... with the count, so a stream of them stays readable.
            self.stats.move_errors += 1;
            let n = self.stats.move_errors;
            if n == 1 || (n % 10 == 0 && n.to_string().trim_start_matches('1').bytes().all(|b| b == b'0')) {
                cx.log(&format!("synth: player movement refused ({n} so far): {err:?}"));
            }
        }
    }
}
