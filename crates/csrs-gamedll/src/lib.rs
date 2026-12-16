// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 task 6b (remediated in 6b-R): the compatibility adapter that hosts ReGameDLL, the C ABI game library
//! `cs_server.so`, behind the native game interface (`docs/game-interface.md`, sections 11, 17.4, 19 and 20). It is
//! the only crate of the stage with `unsafe` besides `csrs-abi`'s layout mirrors, and it runs only in an i686 process
//! that can load the library. It is never part of the wasm build, and nothing of the permanent native architecture
//! depends on it.
//!
//! Towards the engine it implements the native traits: [`CEdictStore`] is an `EntityStore` (and `StringStore`) whose
//! records are the `entvars_t`s of `edict_t`s in C memory, and [`CGame`] is a `Game` whose
//! [`CGame::legacy_hooks`] carry the two C callbacks the engine runs nested (`SetAbsBox`, `OnFreeEntPrivateData`).
//! Towards ReGameDLL it fills the C tables: the 159 `enginefuncs_t` slots, `globalvars_t`, the `cvar_t`s,
//! `playermove_t` for `PM_Init`.
//!
//! Modules (all private, review H1):
//! - `heap`: the C-visible memory (edict block, side table, string arena, private data, lent files), jointly owned by
//!   the store and the game, leaked under a real library.
//! - `region`: the edict block as address arithmetic (`edict_t *` to slot and back) without touching the store.
//! - `cmem`: the growable string arena and the other blocks C holds pointers into.
//! - `foreign`: the fault-free read of a `string_t` outside known memory (real target only).
//! - `store`: [`CEdictStore`] and its record [`CEdict`]; data only.
//! - `legacy`: the C game's nested callbacks, run with the engine's context lent on.
//! - `active`: the lent context: the engine context of the call into C in progress, taken while in use.
//! - `engfuncs`: the engine table, one trampoline per implemented slot, a fail-stop stub for every other.
//! - `adapter`: the state the trampolines reach (the library, globals, cvars, the message being built).
//! - `game`: [`CGame`], the engine-to-game calls through `DLL_FUNCTIONS` and `NEW_DLL_FUNCTIONS`.
//! - `library`: loading the shared object (`dlopen`, once per process) and the [`GameLibrary`] seam.
//! - [`report`]: what did not work: unsupported slots, refused calls, bad pointers, panics, and the coverage table.
//!
//! **Soundness rules** (section 20.3, revising 17.4 after the independent review):
//! 1. A pointer published to C is derived from an allocation's raw base (`alloc`, `Box::into_raw`), never from a
//!    reference: the edict block and side table, the arena blocks, private data blocks.
//! 2. Pointers from C are checked before use: null, inside the edict block, at a record boundary. The check compares
//!    addresses and never dereferences.
//! 3. A record reference covers `entvars_t` only; the slot words (`free`, `serialnumber`, `pvPrivateData`) are read
//!    and written only through the block's raw base. No record reference is held while C runs.
//! 4. The engine context is **lent down**: a call into C publishes a reborrow of the `&mut` its caller holds, for that
//!    call only; a trampoline **takes** it while it holds the `&mut` made from it, and republishes a reborrow of that
//!    for any nested call into C (the game's `OnFreeEntPrivateData` and `SetAbsBox` included). Every `&mut` is a child
//!    of the one below it on the stack.
//! 5. Every entry from C into Rust runs wholly inside a guard: a panic is caught, poisons the adapter (every later
//!    entry is refused) and is re-raised by the first Rust frame once C has returned. An unsupported engine function
//!    stops the process by default ([`OnUnsupported`]).
//! 6. One game library per process, on one thread: [`library::SharedObject::open`] claims the process once, for good.
//! 7. Memory C has seen lives as long as the library may use it: jointly owned by store and game, never freed under a
//!    real library ([`GameLibrary::process_global`]).
#![deny(unsafe_op_in_unsafe_fn)]
// The C mirrors and slot names keep the C spelling.
#![allow(non_snake_case)]

mod active;
mod adapter;
mod animtrace;
mod blend;
mod cmem;
mod engfuncs;
mod foreign;
mod fs;
mod game;
mod heap;
mod legacy;
mod navpin;
mod pmove;
mod netstate;
mod region;
pub mod report;
mod store;

/// The library seam: [`GameLibrary`] (an `unsafe trait`), the shared object, class functions, load errors.
pub mod library;
pub use blend::GameBones;

pub use adapter::{Config, OnUnsupported};
pub use game::{CGame, LoadError};
pub use heap::MAX_EDICTS;
pub use library::{ClassFn, GameLibrary, OpenError};
pub use store::{CEdict, CEdictStore, StoreError};
