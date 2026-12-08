// SPDX-License-Identifier: GPL-3.0-or-later
//! Counter-Strike player movement: a bit-for-bit Rust port of ReGameDLL_CS's `pm_shared.cpp`
//! (stage S2 of `BUILD-PLAN.md`).
//!
//! **Canonical variant (S2 task 5, D16).** The port matches the ReGameDLL build the reference
//! server runs, as compiled (`server/Dockerfile` of the CSJS fork): `REGAMEDLL_FIXES`,
//! `REGAMEDLL_ADD`, `REGAMEDLL_API`, `CLIENT_WEAPONS`, `BUILD_LATEST`, `USE_QSTRING`; not
//! `CLIENT_DLL`, not `PLAY_GAMEDLL` (so `real_t` is `float`), not `REGAMEDLL_SSE`, not
//! `HAVE_OPT_STRTOOLS`. Floating point is IEEE single/double with SSE2 semantics (no x87 excess
//! precision); `docs/pmove-format.md` lists where the x87 build differs. The client's own copy
//! (`cs16-client`'s `pm_shared`) differs in prediction-only paths; those are documented, not ported.
//!
//! Structure:
//! - [`abi`]: `#[repr(C)]` `playermove_t` and friends, so the engine's struct is used in place.
//! - [`world`]: the [`World`](world::World) trait for every engine query the movement code makes,
//!   and [`Callbacks`](world::Callbacks), which forwards to the function pointers in `playermove_t`.
//! - [`state::PmState`]: what the C keeps in globals (stuck table and offsets, texture types).
//! - [`game::GameInputs`]: ReGameDLL cvars and player fields that are not in `playermove_t`.
//! - [`movement`]: the functions, `pm_init` and `pm_move` as entry points.
//!
//! Precision rules (see `vecmath.rs`): no fused multiply-add, no platform math; sine and cosine
//! come from `csrs-math`; `sqrt` is IEEE (correctly rounded on every target).

#[cfg(all(target_arch = "x86", not(target_feature = "sse2")))]
compile_error!("csrs-pmove needs SSE2 on x86: x87 arithmetic rounds differently");

pub mod abi;
pub mod consts;
pub mod game;
pub mod movement;
pub mod state;
pub mod vecmath;
pub mod world;

pub use game::{GameInputs, MovementVersion};
pub use movement::{find_texture_type, pm_init, pm_move};
pub use state::PmState;
pub use world::{Callbacks, World};
