// SPDX-License-Identifier: GPL-3.0-or-later
//! The shared entity fields: the [`Record`] accessor trait, the native flat record (decision G2), and the
//! [`EntityStore`] that holds one record per slot (decision G1, rule O1).
//!
//! **Why accessors, not public fields.** Stage S5 keeps ReGameDLL entities in C memory (`entvars_t` in the i386
//! layout, `csrs-gamedll`) next to native ones. Engine code, and native game code that should not care which kind
//! of store it runs on, reads and writes fields only through this trait, so the same code is correct over either
//! representation: entity references are `Option<EntityId>` here and edict pointers there; `modelindex` is typed
//! here and an `int` there. `csrs-game-synth` runs its tests on two stores of different layout to keep this true.
//!
//! **Field writes (rule F1, the answer to "what does a direct mutation do").** A setter is a plain field write. It
//! takes effect at the next read of that field, by anyone, and does nothing else:
//! - the area tree keeps the entity where its **last link** put it (with the abs box computed then) until the next
//!   relink: `set_origin`, `set_size`, `set_model`, the physics step, or any other service that links;
//! - `absmin`/`absmax` change only at a link, from the [`AbsBoxRule`] and the fields of that moment;
//! - collision queries read `origin`, `angles`, `mins`, `maxs`, `solid`, `skin`, `owner`, `flags` and the bone
//!   inputs **at the query** from the record, so a write is seen by the next trace even before a relink (as in C,
//!   where `SV_ClipMoveToEntity` reads `ent->v`);
//! - the studio hull cache is never invalidated; it is keyed instead, as in C (`Mod_HullForStudio`): model, frame,
//!   sequence, angles, origin, size, controllers and blending, compared exactly, so a change to any of those
//!   misses the cache. Two inputs are **not** in the key, as in C: `gamestate` (the shield rule) and whatever
//!   private state the game's `Bones` reads besides the published fields. A change to only those can be served a
//!   stale entry (`docs/s4-results.md`, 4f item 7); a native `Bones` must therefore compute bones from the
//!   published fields alone.
//!
//! That is the C engine's behaviour field for field (`SV_LinkEdict`, `sv_world.c:625`ff.); the native interface
//! states it instead of leaving it implicit.

use crate::id::EntityId;
use crate::strings::StringPool;
use crate::types::{AbsBoxRule, EntFlags, ModelIndex, MoveType, Solid, StrId, Vec3};

macro_rules! record {
    ($( $(#[$m:meta])* $get:ident / $set:ident : $ty:ty ),* $(,)?) => {
        /// The shared fields of one entity (the `entvars_t` role), read and written in place.
        ///
        /// Getters return copies (every field type is `Copy`), so no reference into a record outlives the
        /// expression that reads it; the borrow checker then enforces rule R1 at every service call.
        pub trait Record {
            $( $(#[$m])* fn $get(&self) -> $ty; fn $set(&mut self, v: $ty); )*
            /// `SV_InitEdict` (`sv_game.c:969-982`): every field zero except the four controllers (0x7F).
            fn reset(&mut self);
        }

        /// The native record: one flat struct (decision G2). Not `Clone`, not `Copy` (rule O1): there is one record
        /// per slot and nowhere else to keep its fields.
        #[derive(Debug, Default)]
        pub struct NativeRecord {
            $( $get: $ty, )*
        }

        impl Record for NativeRecord {
            $(
                #[inline]
                fn $get(&self) -> $ty { self.$get }
                #[inline]
                fn $set(&mut self, v: $ty) { self.$get = v; }
            )*
            fn reset(&mut self) {
                *self = NativeRecord { controller: [0x7F; 4], ..NativeRecord::default() };
            }
        }

        /// Every field, in declaration order, for state hashes and tests.
        pub fn visit_fields<R: Record + ?Sized>(r: &R, v: &mut dyn FieldVisitor) {
            $( v.field(stringify!($get), FieldValue::from(r.$get())); )*
        }
    };
}

record! {
    classname / set_classname: StrId,
    targetname / set_targetname: StrId,
    target / set_target: StrId,
    /// The model's name (`pev->model`); `modelindex` is what the engine uses.
    model / set_model_name: StrId,
    modelindex / set_modelindex: ModelIndex,
    origin / set_origin: Vec3,
    angles / set_angles: Vec3,
    v_angle / set_v_angle: Vec3,
    punchangle / set_punchangle: Vec3,
    avelocity / set_avelocity: Vec3,
    velocity / set_velocity: Vec3,
    basevelocity / set_basevelocity: Vec3,
    clbasevelocity / set_clbasevelocity: Vec3,
    movedir / set_movedir: Vec3,
    view_ofs / set_view_ofs: Vec3,
    mins / set_mins: Vec3,
    maxs / set_maxs: Vec3,
    /// `maxs - mins`, written by `SetSize` (named so it is not confused with the `set_size` service).
    size / set_size_vec: Vec3,
    /// Written by the engine at link time only (see the module notes).
    absmin / set_absmin: Vec3,
    absmax / set_absmax: Vec3,
    solid / set_solid: Solid,
    movetype / set_movetype: MoveType,
    flags / set_flags: EntFlags,
    effects / set_effects: i32,
    skin / set_skin: i32,
    rendermode / set_rendermode: i32,
    spawnflags / set_spawnflags: i32,
    waterlevel / set_waterlevel: i32,
    watertype / set_watertype: i32,
    deadflag / set_deadflag: i32,
    team / set_team: i32,
    playerclass / set_playerclass: i32,
    groupinfo / set_groupinfo: i32,
    button / set_button: i32,
    impulse / set_impulse: i32,
    oldbuttons / set_oldbuttons: i32,
    fixangle / set_fixangle: i32,
    light_level / set_light_level: i32,
    /// `bInDuck`, `flTimeStepSound`, `flSwimTime`, `flDuckTime`, `iStepLeft`: integers in `entvars_t`, floats
    /// in `playermove_t`; the engine's copies between them truncate, so the record keeps the C type.
    in_duck / set_in_duck: i32,
    time_step_sound / set_time_step_sound: i32,
    swim_time / set_swim_time: i32,
    duck_time / set_duck_time: i32,
    step_left / set_step_left: i32,
    fall_velocity / set_fall_velocity: f32,
    gravity / set_gravity: f32,
    friction / set_friction: f32,
    ltime / set_ltime: f32,
    nextthink / set_nextthink: f32,
    speed / set_speed: f32,
    dmg / set_dmg: f32,
    health / set_health: f32,
    takedamage / set_takedamage: f32,
    maxspeed / set_maxspeed: f32,
    teleport_time / set_teleport_time: f32,
    /// `animtime`: clamped by the engine after a client's commands (`SV_ParseClientMove`).
    animtime / set_animtime: f32,
    /// `oldorigin`: `MOVETYPE_COMPOUND` keeps the parent's last origin here (`sv_phys.c:1252-1294`).
    oldorigin / set_oldorigin: Vec3,
    /// The water and damage clocks `SV_WaterMove` keeps for `MOVETYPE_STEP` and `PUSHSTEP` (`sv_move.c:106-200`).
    air_finished / set_air_finished: f32,
    pain_finished / set_pain_finished: f32,
    dmgtime / set_dmgtime: f32,
    radsuit_finished / set_radsuit_finished: f32,
    owner / set_owner: Option<EntityId>,
    groundentity / set_groundentity: Option<EntityId>,
    aiment / set_aiment: Option<EntityId>,
    iuser / set_iuser: [i32; 4],
    fuser / set_fuser: [f32; 4],
    vuser / set_vuser: [Vec3; 4],
    /// Bone inputs (hook data, `docs/game-interface.md` 7.2): read at the moment of a hitbox trace.
    frame / set_frame: f32,
    sequence / set_sequence: i32,
    controller / set_controller: [u8; 4],
    blending / set_blending: [u8; 2],
    gamestate / set_gamestate: i32,
    /// How the engine computes `absmin`/`absmax` at each link (hook data).
    abs_box_rule / set_abs_box_rule: AbsBoxRule,
    // ---- networked fields (S4 task 5c): read by the game's network events and by the engine's sign-on ----
    /// `pev->netname`: the engine writes the client's name here at `spawn` and at each userinfo change
    /// (`SV_PutClientInServer`, `SV_UserinfoChanged`).
    netname / set_netname: StrId,
    /// `pev->message`: for the world, the map's title, sent in `svc_serverdata`.
    message / set_message: StrId,
    /// `pev->colormap`: the engine writes the player's entity number at `spawn`.
    colormap / set_colormap: i32,
    renderamt / set_renderamt: f32,
    rendercolor / set_rendercolor: Vec3,
    renderfx / set_renderfx: i32,
    scale / set_scale: f32,
    framerate / set_framerate: f32,
    body / set_body: i32,
    gaitsequence / set_gaitsequence: i32,
    /// The view and weapon models, as model names (`string_t`); the game library turns them into indices.
    viewmodel / set_viewmodel: StrId,
    weaponmodel / set_weaponmodel: StrId,
    /// `pev->weapons`: a bit mask (the client draws the health HUD only with the suit bit, 31).
    weapons / set_weapons: i32,
    fov / set_fov: f32,
    weaponanim / set_weaponanim: i32,
    pushmsec / set_pushmsec: i32,
    max_health / set_max_health: f32,
    armorvalue / set_armorvalue: f32,
    /// Beam and impact fields of `entity_state_t` (`startpos`, `endpos`, `impacttime`, `starttime`).
    startpos / set_startpos: Vec3,
    endpos / set_endpos: Vec3,
    impacttime / set_impacttime: f32,
    starttime / set_starttime: f32,
}

/// One field's value, for hashing and printing records without knowing their type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldValue {
    I32(i32),
    F32(f32),
    Vec3(Vec3),
    Bytes4([u8; 4]),
    Bytes2([u8; 2]),
    I4([i32; 4]),
    F4([f32; 4]),
    V4([Vec3; 4]),
    Entity(Option<EntityId>),
    AbsBox(AbsBoxRule),
}

macro_rules! from_value {
    ($($t:ty => |$x:ident| $e:expr),* $(,)?) => { $(impl From<$t> for FieldValue { fn from($x: $t) -> Self { $e } })* };
}
from_value! {
    i32 => |v| FieldValue::I32(v),
    f32 => |v| FieldValue::F32(v),
    Vec3 => |v| FieldValue::Vec3(v),
    [u8; 4] => |v| FieldValue::Bytes4(v),
    [u8; 2] => |v| FieldValue::Bytes2(v),
    [i32; 4] => |v| FieldValue::I4(v),
    [f32; 4] => |v| FieldValue::F4(v),
    [Vec3; 4] => |v| FieldValue::V4(v),
    Option<EntityId> => |v| FieldValue::Entity(v),
    AbsBoxRule => |v| FieldValue::AbsBox(v),
    StrId => |v| FieldValue::I32(v.0 as i32),
    ModelIndex => |v| FieldValue::I32(i32::from(v.0)),
    Solid => |v| FieldValue::I32(v.0),
    MoveType => |v| FieldValue::I32(v.0),
    EntFlags => |v| FieldValue::I32(v.0),
}

pub trait FieldVisitor {
    fn field(&mut self, name: &'static str, v: FieldValue);
}

/// The records of every slot. The engine owns the store; slot bookkeeping (free flag, serial, free time, links)
/// is the engine's, not the store's (`docs/game-interface.md`, section 5).
pub trait EntityStore {
    type Rec: Record;
    /// Slots that exist (in use or free).
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The most slots the store can hold (`max_edicts`). A C store is fixed-capacity because C keeps record
    /// pointers (spike lesson 1); the native store may grow.
    fn capacity(&self) -> usize;
    /// Makes slots `len()..n` exist, each [`Record::reset`]. `n` never exceeds `capacity()`.
    fn grow_to(&mut self, n: usize);
    fn get(&self, index: usize) -> Option<&Self::Rec>;
    fn get_mut(&mut self, index: usize) -> Option<&mut Self::Rec>;

    // ---- strings (S4 task 6b, decision D24) ----
    //
    // The store holds the string pool because a C store's `StrId` is a `string_t` offset that C resolves itself
    // (`crate::strings`). The engine allocates and reads every string through these.

    /// `ALLOC_STRING`, with the escape rule of [`crate::strings::process_escapes`].
    fn alloc_string(&mut self, s: &str) -> StrId;
    /// The text of an id; empty for one the store cannot resolve (a C store also reports it).
    fn string(&self, s: StrId) -> &str;
    /// Drops the map's strings (`Mem_EmptyPool( svgame.stringspool )` at deactivation, `sv_init.c:705`).
    fn clear_strings(&mut self);

    // ---- slot hooks (S4 task 6b) ----
    //
    // For a store whose records another runtime reads too (ReGameDLL through `csrs-gamedll`): the engine tells it what
    // the C engine does to an `edict_t` at the same point. A native store ignores all three.

    /// `SV_InitEdict` (`sv_game.c:969-982`), before the record is [`Record::reset`]: the slot is in use, with
    /// `serial`. The C store frees private data left on the slot and mirrors `free` and `serialnumber`.
    fn slot_init(&mut self, _index: usize, _serial: u32) {}
    /// `SV_FreeEdict` (`sv_game.c:990-1018`), after the unlink and before the engine clears the record's fields: the
    /// slot is free, with its new `serial`. The C store calls the game's `OnFreeEntPrivateData` here, then frees the
    /// private data, as `SV_FreePrivateData` does at that point.
    fn slot_free(&mut self, _index: usize, _serial: u32, _freetime: f32) {}
    /// `pfnSetAbsBox` at a link (`sv_world.c:636`): `true` when the store wrote `absmin`/`absmax` itself (the C
    /// game's own `SetAbsBox`); `false` lets the engine apply the record's [`AbsBoxRule`].
    fn link_abs_box(&mut self, _index: usize) -> bool {
        false
    }
}

/// The native store: a growable `Vec` of [`NativeRecord`], and the native [`StringPool`].
#[derive(Debug)]
pub struct NativeStore {
    recs: Vec<NativeRecord>,
    capacity: usize,
    strings: StringPool,
}

impl NativeStore {
    pub fn new(capacity: usize) -> Self {
        NativeStore { recs: Vec::new(), capacity, strings: StringPool::default() }
    }
}

impl EntityStore for NativeStore {
    type Rec = NativeRecord;
    fn len(&self) -> usize {
        self.recs.len()
    }
    fn capacity(&self) -> usize {
        self.capacity
    }
    fn grow_to(&mut self, n: usize) {
        while self.recs.len() < n.min(self.capacity) {
            let mut r = NativeRecord::default();
            r.reset();
            self.recs.push(r);
        }
    }
    fn get(&self, index: usize) -> Option<&NativeRecord> {
        self.recs.get(index)
    }
    fn get_mut(&mut self, index: usize) -> Option<&mut NativeRecord> {
        self.recs.get_mut(index)
    }
    fn alloc_string(&mut self, s: &str) -> StrId {
        self.strings.alloc(s)
    }
    fn string(&self, s: StrId) -> &str {
        self.strings.get(s)
    }
    fn clear_strings(&mut self) {
        self.strings.clear();
    }
}
