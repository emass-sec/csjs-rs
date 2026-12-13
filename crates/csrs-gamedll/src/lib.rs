// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 task 6b: the compatibility adapter that hosts ReGameDLL, the C ABI game library `cs_server.so`, behind
//! the native game interface (`docs/game-interface.md`, sections 11, 17.4 and 19). It is the only crate of the stage
//! with `unsafe` besides `csrs-abi`'s layout mirrors, and it runs only in an i686 process that can load the library.
//! It is never part of the wasm build.
//!
//! Towards the engine it implements the native traits: [`CEdictStore`] is an `EntityStore` whose records are `edict_t`s
//! in C memory, and [`CGame`] is a `Game`. Towards ReGameDLL it fills the C tables: the 159 `enginefuncs_t` slots
//! ([`engfuncs`]), `globalvars_t`, the `cvar_t`s, `playermove_t` for `PM_Init`.
//!
//! - [`region`]: the edict block as address arithmetic (`edict_t *` to slot and back) without touching the store.
//! - [`cmem`]: the memory C holds pointers into besides the edicts: the string arena, private data, loaded files.
//! - [`store`]: [`CEdictStore`] and its record [`CEdict`]; the slot hooks call the game's `OnFreeEntPrivateData` and
//!   `SetAbsBox` nested, with the context withdrawn.
//! - [`active`]: the scoped context: the engine context of the call into C in progress, as a raw pointer.
//! - [`engfuncs`]: the engine table, one trampoline per implemented slot, a reporting stub for every other.
//! - [`adapter`]: the state the trampolines reach (the library, globals, cvars, the message being built).
//! - [`game`]: [`CGame`], the engine-to-game calls through `DLL_FUNCTIONS` and `NEW_DLL_FUNCTIONS`.
//! - [`library`]: loading the shared object (`dlopen`) and the [`GameLibrary`] seam a test stand-in also fills.
//! - [`report`]: what did not work: unsupported slots, refused calls, bad pointers, panics, and the coverage table.
//!
//! **Soundness rules** (section 17.4, from the S4 task 5a spike and its Miri findings):
//! 1. A pointer published to C is derived from an allocation's raw base (`alloc`, `Box::into_raw`), never from a
//!    reference: [`region::Region::ptr`], the arena base, private data blocks.
//! 2. Pointers from C are checked before use: null, inside the edict block, at a record boundary
//!    ([`region::Region::index_of`]). The check compares addresses and never dereferences.
//! 3. No Rust reference into edict memory is held while C runs. Records are `UnsafeCell`s, so a shared reference does
//!    not even claim immutability; the engine never holds one across a call that can reach C.
//! 4. The engine context is published to the trampolines only for the call into C that needs it, as a raw pointer
//!    restored on return; it is withdrawn while a hook runs, so C cannot re-enter the engine from `SetAbsBox` or
//!    `OnFreeEntPrivateData` (the reference engine shows it never does). A trampoline holds its `&mut` to the
//!    context only while it calls the engine, never across a call into C.
//! 5. Every trampoline catches panics (`catch_unwind`); a panic never unwinds into C. It is reported, and the call
//!    returns the slot's failure value.
//! 6. One thread, one game library per process (the library's own globals are process-wide).
#![deny(unsafe_op_in_unsafe_fn)]
// The C mirrors and slot names keep the C spelling.
#![allow(non_snake_case)]

pub mod active;
pub mod adapter;
pub mod cmem;
pub mod engfuncs;
pub mod game;
pub mod library;
pub mod region;
pub mod report;
pub mod store;

pub use adapter::Config;
pub use game::{CGame, LoadError};
pub use library::GameLibrary;
pub use store::{CEdict, CEdictStore};
