// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S3, task 1: record the WebSocket traffic between the unmodified browser client and the
//! unmodified server, as the oracle for the protocol crates.
//!
//! - [`proxy`]: a byte-transparent TCP proxy (std only, one thread per direction);
//! - [`ws`]: the passive RFC 6455 parser that turns each direction into messages;
//! - [`format`]: the capture file;
//! - [`summary`]: a first look at a capture (datagram classes, out-of-band commands).
//!
//! Captures go to `private/` and are never committed: they can contain file-transfer bytes.

pub mod format;
pub mod proxy;
pub mod summary;
/// The frame parser, now in `csrs-ws` (shared with the S4 host).
pub use csrs_ws::parse as ws;
