// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 (task 4): the Xash3D server's world queries, in Rust, **bit for bit**: hull traces, point
//! contents, box hulls, brush entities (moved and rotated), the area tree with its entity links, and the
//! `SV_Move` traces the game library asks for. Player movement's queries (the `playermove_t` callbacks) are
//! answered by [`pm`]; the game library's (`pfnTraceLine` and the rest) by [`sv`].
//!
//! The oracle is the SSE2 engine: every recorded query (`sse2full-cov-*`) and every random query of task 2c
//! is asked again here and compared field by field, floats by bits (`csrs-spy`'s `world_parity` example,
//! `docs/s4-results.md`, task 4). Every function names the engine function and lines it follows.
//!
//! Rules this crate keeps:
//! - **The C operation order**, single precision, no fused multiply-add (the SSE2 build's semantics);
//!   `sinf`/`cosf` from `csrs-math`.
//! - **No C ABI here.** Entities, traces and hulls are typed Rust values. The C layouts (`edict_t`,
//!   `physent_t`, `TraceResult`, `pmtrace_t`) belong to the adapter and the parity tools.
//! - **Malformed data is refused, never followed.** Where the engine would read outside an array or loop
//!   forever, a query returns [`Error::Malformed`]; where the engine itself stops the server (`Host_Error`),
//!   [`Error::Host`]. Neither happens on a well-formed map.
//! - No `unsafe`, no I/O, no globals: the engine's static box hull and area tree are values.
#![forbid(unsafe_code)]

pub mod area;
pub mod consts;
pub mod hull;
pub mod map;
pub mod math;
pub mod pm;
pub mod studio;
pub mod sv;
pub mod trace;
pub mod vis;

pub use hull::{BoxHull, Hull};
pub use map::{BrushModel, Map, ModelRef};
pub use pm::{PhysEnt, PlayerHulls, PmWorld};
pub use sv::{Bodies, Body, Entities, SvWorld};
pub use trace::{Trace, TracePlane};

/// Why a query has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data would make the engine read outside its arrays or never finish (a deviation: refused).
    Malformed(&'static str),
    /// The engine stops the server here (`Host_Error`), with its message.
    Host(String),
    /// The engine answers this, but `csrs-world` does not yet.
    Unsupported(&'static str),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Malformed(m) => write!(f, "malformed world data: {m}"),
            Error::Host(m) => write!(f, "Host_Error: {m}"),
            Error::Unsupported(m) => write!(f, "not supported yet: {m}"),
        }
    }
}

impl std::error::Error for Error {}
