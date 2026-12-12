// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's delta encoding (`engine/common/net_encode.c`) in Rust, protocol 49, for stage S3.
//!
//! Layers, bottom up (bit I/O is `csrs-bitio`; compression and the netchan are elsewhere, and
//! message dispatch belongs to `csrs-msg`):
//! - [`layout`]: the six structures as byte images in the engine's memory layout, and the engine's
//!   field tables (whose order is the wire's name index).
//! - [`script`], [`table`]: `delta.lst` read like the engine reads it, the server's tables, the
//!   `svc_deltatable` messages, the client's tables built from them.
//! - [`num`], [`field`]: one field: compare, encode, read, copy, with the engine's arithmetic.
//! - [`codec`]: whole structures with their framing bits, and `Delta_TestBaseline`.
//! - [`encoders`]: the game library's custom encoders (ReGameDLL's three, ported).
//! - [`snapshot`]: frames and baselines: which state each update deltas from, on both sides.
//!
//! **Engine behaviour is kept, and labelled.** The docs of each item say what is protocol (the
//! peer depends on it) and what is an engine accident kept for parity. `docs/s3-results.md`
//! (task 4) lists both. GoldSrc's protocol 48 paths (`Delta_*GSFields`) are out of scope.

#![forbid(unsafe_code)]
pub mod codec;
pub mod encoders;
pub mod field;
pub mod layout;
pub mod num;
pub mod script;
pub mod snapshot;
pub mod table;

pub use codec::{DeltaType, EntityUpdate, Error, Sent};
pub use encoders::{Encoder, NoEncoder, ReGame, UnsetList};
pub use field::Raw;
pub use layout::{layout, State, StructId};
pub use table::{ClientTables, Field, Table, TableId, Tables};
