// SPDX-License-Identifier: GPL-3.0-or-later
//! WebSocket framing and handshake (RFC 6455) for the engine's transport, with no outside crates.
//!
//! The engine's own listener (`engine/common/net_websocket.c`, libwebsockets) carries **one engine datagram in one
//! binary message**, with no application header; text frames, messages under 4 bytes and messages over
//! `NET_MAX_FRAGMENT` (65535) close the connection; `GET /healthz` answers 200; only the path `/ws` upgrades
//! (`net_websocket.c:117-206`, inherited from S3, `docs/protocol.md`). This crate has the pieces a host needs to do
//! the same over a byte stream:
//! - [`parse`]: an incremental frame parser for one direction (moved here from `csrs-capture`, which uses it to watch
//!   traffic it forwards unchanged);
//! - [`frame`]: writing frames (a server sends unmasked frames, a client masked ones);
//! - [`handshake`]: the HTTP upgrade, with `Sec-WebSocket-Accept` computed by [`sha1`] and [`base64`].
//!
//! Nothing here opens a socket: the host owns the streams (`csrs-host`).
#![forbid(unsafe_code)]

pub mod base64;
pub mod frame;
pub mod handshake;
pub mod parse;
pub mod sha1;

/// `NET_MAX_FRAGMENT` (`common/netchan.h:45`): the largest datagram the engine receives over a WebSocket
/// (`peer->incoming`, `net_websocket.c:28`).
pub const NET_MAX_FRAGMENT: usize = 65535;
