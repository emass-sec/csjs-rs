// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 (task 5b): the native game interface, `docs/game-interface.md`.
//!
//! - [`id`]: [`EntityId`] (slot + serial) and [`ClientId`].
//! - [`record`]: the [`Record`] accessor trait for the shared fields, the native flat record, and the
//!   [`EntityStore`] (decisions G1, G2; rule F1 on field writes).
//! - [`context`]: the engine services a game may call ([`Context`]).
//! - [`game`]: the events the engine calls ([`Game`]).
//! - [`movement`]: one command's movement state and the world lent for it.
//! - [`net`]: what clients are shown (entity, client and weapon state), messages, and the default mapping (5c).
//! - [`rng`]: Xash3D's random generator with an explicit seed (G7).
//! - [`strings`]: the [`StringStore`] trait, the string pool a native store keeps, and the engine's escape rule (D24).
//! - [`legacy`]: **compatibility only**, the hooks through which the engine runs a C game library's code mid-service
//!   (section 20); a native game never uses it.
//!
//! The crate depends on `csrs-world` for trace, contents and model types (G6) and on nothing else: no C ABI, no OS,
//! no transport, no `unsafe` (principle P5). `csrs-engine` implements [`Context`]; games implement [`Game`].
#![forbid(unsafe_code)]

pub mod context;
pub mod game;
pub mod id;
pub mod legacy;
pub mod movement;
pub mod net;
pub mod record;
pub mod rng;
pub mod strings;
pub mod types;

pub use context::{Context, CvarView, EngineError, Query, Rec, SetKind, TraceOptions, TraceResult, VisSet, Visibility};
pub use game::{Game, Spawned};
pub use id::{ClientId, EntityId};
pub use movement::{BotMove, MoveEnt, MoveSound, MoveTouch, MoveVars, MoveWorld, PlayerMoveState, UserCmd};
pub use net::{ClientData, Dest, EntityState, EventParams, ForceType, MsgArg, MsgSize, PackCandidate, UserMsgId, ViewSets, WeaponData};
pub use record::{EntityStore, FieldValue, FieldVisitor, NativeRecord, NativeStore, Record};
pub use rng::XashRng;
pub use legacy::{LegacyHooks, NestedEvent};
pub use strings::{StringPool, StringStore};
pub use types::{AbsBoxRule, EntFlags, DEFAULT_PLAYER_HULLS, HullKind, IgnoreMonsters, ModelIndex, ModelKind, ModelView, MoveType, Solid, SoundIndex, StrField, StrId, Vec3};
