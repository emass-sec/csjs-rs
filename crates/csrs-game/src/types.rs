// SPDX-License-Identifier: GPL-3.0-or-later
//! Typed values for the shared fields (principle P3).
//!
//! `solid`, `movetype` and `flags` are newtypes over the C integer with named constants, not closed enums: a C
//! store (ReGameDLL through `csrs-gamedll`, stage S5) may hold any integer there, and the engine must then do what
//! the C engine does with it (fall through its `switch`es), so the value has to survive unchanged. A native game
//! still cannot pass a `movetype` where a `solid` is wanted.

pub use csrs_world::math::Vec3;

macro_rules! int_newtype {
    ($(#[$m:meta])* $name:ident { $($(#[$cm:meta])* $c:ident = $v:expr),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
        pub struct $name(pub i32);
        impl $name {
            $($(#[$cm])* pub const $c: $name = $name($v);)*
        }
    };
}

int_newtype! {
    /// `SOLID_*` (`common/const.h`).
    Solid {
        NOT = 0, TRIGGER = 1, BBOX = 2, SLIDEBOX = 3, BSP = 4, CUSTOM = 5, PORTAL = 6,
    }
}

int_newtype! {
    /// `MOVETYPE_*` (`common/const.h:68-84`).
    MoveType {
        NONE = 0, WALK = 3, STEP = 4, FLY = 5, TOSS = 6, PUSH = 7, NOCLIP = 8, FLYMISSILE = 9, BOUNCE = 10,
        BOUNCEMISSILE = 11, FOLLOW = 12, PUSHSTEP = 13, COMPOUND = 14,
    }
}

/// `entvars_t::flags` (`FL_*`, `common/const.h:26-51`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct EntFlags(pub i32);

impl EntFlags {
    pub const FLY: EntFlags = EntFlags(1 << 0);
    pub const SWIM: EntFlags = EntFlags(1 << 1);
    pub const CONVEYOR: EntFlags = EntFlags(1 << 2);
    pub const CLIENT: EntFlags = EntFlags(1 << 3);
    pub const INWATER: EntFlags = EntFlags(1 << 4);
    pub const MONSTER: EntFlags = EntFlags(1 << 5);
    pub const GODMODE: EntFlags = EntFlags(1 << 6);
    pub const NOTARGET: EntFlags = EntFlags(1 << 7);
    pub const SKIPLOCALHOST: EntFlags = EntFlags(1 << 8);
    pub const ONGROUND: EntFlags = EntFlags(1 << 9);
    pub const PARTIALGROUND: EntFlags = EntFlags(1 << 10);
    pub const WATERJUMP: EntFlags = EntFlags(1 << 11);
    pub const FROZEN: EntFlags = EntFlags(1 << 12);
    pub const FAKECLIENT: EntFlags = EntFlags(1 << 13);
    pub const DUCKING: EntFlags = EntFlags(1 << 14);
    pub const FLOAT: EntFlags = EntFlags(1 << 15);
    pub const GRAPHED: EntFlags = EntFlags(1 << 16);
    pub const IMMUNE_WATER: EntFlags = EntFlags(1 << 17);
    pub const IMMUNE_SLIME: EntFlags = EntFlags(1 << 18);
    pub const IMMUNE_LAVA: EntFlags = EntFlags(1 << 19);
    pub const PROXY: EntFlags = EntFlags(1 << 20);
    pub const ALWAYSTHINK: EntFlags = EntFlags(1 << 21);
    pub const BASEVELOCITY: EntFlags = EntFlags(1 << 22);
    pub const MONSTERCLIP: EntFlags = EntFlags(1 << 23);
    pub const ONTRAIN: EntFlags = EntFlags(1 << 24);
    pub const WORLDBRUSH: EntFlags = EntFlags(1 << 25);
    pub const SPECTATOR: EntFlags = EntFlags(1 << 26);
    pub const CUSTOMENTITY: EntFlags = EntFlags(1 << 29);
    /// Deferred free: at the end of the entity's physics step once the server is active; suppresses its touches
    /// and thinks meanwhile (`sv_phys.c:237-243`, `:287`, `:1750`).
    pub const KILLME: EntFlags = EntFlags(1 << 30);
    pub const DORMANT: EntFlags = EntFlags(1 << 31);

    pub const fn contains(self, o: EntFlags) -> bool {
        self.0 & o.0 == o.0
    }
    pub const fn intersects(self, o: EntFlags) -> bool {
        self.0 & o.0 != 0
    }
    #[must_use]
    pub const fn with(self, o: EntFlags) -> EntFlags {
        EntFlags(self.0 | o.0)
    }
    #[must_use]
    pub const fn without(self, o: EntFlags) -> EntFlags {
        EntFlags(self.0 & !o.0)
    }
}

impl core::ops::BitOr for EntFlags {
    type Output = EntFlags;
    fn bitor(self, o: EntFlags) -> EntFlags {
        self.with(o)
    }
}

/// A string in the store's pool (`string_t` on the C store). **Opaque** (D24, modification 4): the bits are the
/// store's own representation (a position in the native pool, a `string_t` offset in the C store). Engine and game
/// code may only compare a `StrId` with [`StrId::EMPTY`], and must test whether a string is empty by its text, never
/// by its id (an empty allocation is a new id in the C store, as in C; the native pool returns `EMPTY`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, PartialOrd, Ord)]
pub struct StrId(u32);

impl StrId {
    /// The empty string, in every store (`iStringNull`).
    pub const EMPTY: StrId = StrId(0);

    /// A handle from a store's own representation. Only a store calls this, for ids it issues or reads from its
    /// own memory; the bits mean nothing to anyone else.
    pub const fn from_bits(bits: u32) -> StrId {
        StrId(bits)
    }

    /// The store's representation of this handle. Only the store that issued it may interpret the result.
    pub const fn to_bits(self) -> u32 {
        self.0
    }
}

/// An index in the model precache table (`modelindex`). 0 is no model, 1 the world.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, PartialOrd, Ord)]
pub struct ModelIndex(pub u16);

impl ModelIndex {
    pub const NONE: ModelIndex = ModelIndex(0);
    pub const WORLD: ModelIndex = ModelIndex(1);
}

/// An index in the sound precache table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, PartialOrd, Ord)]
pub struct SoundIndex(pub u16);

/// How the engine computes an entity's abs box at every relink: hook data the game publishes instead of the C
/// engine's nested `SetAbsBox` call (`docs/game-interface.md`, 7.2).
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum AbsBoxRule {
    /// HLSDK `SetObjectCollisionBox` (ReGameDLL `dlls/cbase.cpp:783-826`): `origin + mins/maxs`, or for a rotated
    /// `SOLID_BSP` a cube of the largest extent; then 1 unit of padding on every side.
    #[default]
    Standard,
    /// `origin + mins` .. `origin + maxs`, no padding: ReGameDLL's three overrides (`CBasePlayerItem`,
    /// `CWeaponBox`, `CArmoury`, `dlls/weapons.cpp:451`, `:2471`, `:2847`).
    Offsets { mins: Vec3, maxs: Vec3 },
}

impl AbsBoxRule {
    /// The box for the current fields, computed in the C operation order (single precision).
    pub fn compute(self, solid: Solid, origin: Vec3, angles: Vec3, mins: Vec3, maxs: Vec3) -> (Vec3, Vec3) {
        match self {
            AbsBoxRule::Standard => {
                let (mut lo, mut hi);
                if solid == Solid::BSP && (angles[0] != 0.0 || angles[1] != 0.0 || angles[2] != 0.0) {
                    let mut max = 0.0f32;
                    for i in 0..3 {
                        let v = mins[i].abs();
                        if v > max {
                            max = v;
                        }
                        let v = maxs[i].abs();
                        if v > max {
                            max = v;
                        }
                    }
                    lo = [origin[0] - max, origin[1] - max, origin[2] - max];
                    hi = [origin[0] + max, origin[1] + max, origin[2] + max];
                } else {
                    lo = [origin[0] + mins[0], origin[1] + mins[1], origin[2] + mins[2]];
                    hi = [origin[0] + maxs[0], origin[1] + maxs[1], origin[2] + maxs[2]];
                }
                for i in 0..3 {
                    lo[i] -= 1.0;
                    hi[i] += 1.0;
                }
                (lo, hi)
            }
            AbsBoxRule::Offsets { mins, maxs } => (
                [origin[0] + mins[0], origin[1] + mins[1], origin[2] + mins[2]],
                [origin[0] + maxs[0], origin[1] + maxs[1], origin[2] + maxs[2]],
            ),
        }
    }
}

/// `TraceLine`'s `fNoMonsters`: which entities a trace may hit.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum IgnoreMonsters {
    /// `dont_ignore_monsters` (`MOVE_NORMAL`).
    #[default]
    No,
    /// `ignore_monsters` (`MOVE_NOMONSTERS`): brush models only.
    Yes,
    /// `missile` (`MOVE_MISSILE`): monsters with a larger box.
    Missile,
}

impl IgnoreMonsters {
    pub fn move_type(self) -> i32 {
        match self {
            IgnoreMonsters::No => 0,
            IgnoreMonsters::Yes => 1,
            IgnoreMonsters::Missile => 2,
        }
    }
}

/// The hull of `TraceHull`: `point_hull` 0, `human_hull` 1, `large_hull` 2, `head_hull` 3.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HullKind(pub i32);

/// The string fields an entity search can match (`pfnFindEntityByString`, `sv_game.c` `gEntvarsDescription`): the
/// ones the shared record has. C also searches `globalname` and `noise`..`noise3`, which no game has needed here
/// (S4 task 6c: ReGameDLL searches `classname`, `targetname`, `target` and, for save games, `globalname`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StrField {
    Classname,
    Targetname,
    Target,
    Model,
    Viewmodel,
    Weaponmodel,
    Netname,
    Message,
}

impl StrField {
    /// The field by its `entvars_t` name, as C's table names it.
    pub fn from_name(name: &[u8]) -> Option<StrField> {
        Some(match name {
            b"classname" => StrField::Classname,
            b"targetname" => StrField::Targetname,
            b"target" => StrField::Target,
            b"model" => StrField::Model,
            b"viewmodel" => StrField::Viewmodel,
            b"weaponmodel" => StrField::Weaponmodel,
            b"netname" => StrField::Netname,
            b"message" => StrField::Message,
            _ => return None,
        })
    }

    /// The field of a record.
    pub fn get<R: crate::Record + ?Sized>(self, r: &R) -> StrId {
        match self {
            StrField::Classname => r.classname(),
            StrField::Targetname => r.targetname(),
            StrField::Target => r.target(),
            StrField::Model => r.model(),
            StrField::Viewmodel => r.viewmodel(),
            StrField::Weaponmodel => r.weaponmodel(),
            StrField::Netname => r.netname(),
            StrField::Message => r.message(),
        }
    }
}

/// What kind of model a precached model index holds (`model_t::type`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelKind {
    /// The world or one of its inline models (`*n`).
    Brush,
    /// A studio model (`.mdl`) the engine loaded.
    Studio,
    /// A sprite (`.spr`) whose header the engine read.
    Sprite,
}

/// A precached model the engine holds (S4 task 6c).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModelView<'a> {
    /// The name it was precached by.
    pub path: &'a str,
    pub kind: ModelKind,
    /// `model_t::numframes`: 2 for brush models (`mod_bmodel.c:2117`), the body variations of a studio model
    /// (`Mod_StudioBodyVariations`), the header's frame count for a sprite.
    pub frames: i32,
}


/// `host.player_mins`/`player_maxs` before the game's `GetHullBounds` (`host.c`; passed in the arrays,
/// `sv_pmove.c:449`): standing, ducked, point, large. The engine starts from these and keeps a hull the game does not
/// answer.
pub const DEFAULT_PLAYER_HULLS: ([Vec3; 4], [Vec3; 4]) = (
    [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    [[16.0, 16.0, 36.0], [16.0, 16.0, 18.0], [0.0; 3], [32.0, 32.0, 32.0]],
);
