// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S3 task 6: the protocol 49 sign-on, from `getchallenge` to `begin`, as typed state
//! machines for both ends.
//!
//! - [`oob`]: the connectionless datagrams of the handshake, parsed as the engine reads them and
//!   written as the engine formats them;
//! - [`client`]: the client's states (`cls.state`, `cls.signon`): challenge, bandwidth test,
//!   `connect`, then `new`, `sendres`, `spawn`, `begin` in answer to the server's messages, and
//!   `reconnect` at a level change;
//! - [`server`]: admission of a `connect` and one slot's states (`cs_*`), moved by the client's
//!   string commands and by level changes, with the shape of each reply;
//! - [`map_crc`]: the map CRC in `svc_serverdata`;
//! - [`cmd`]: how the engine tokenizes command text.
//!
//! **No transport, no engine.** The machines take typed messages and return typed answers. They
//! open no sockets, keep no clock and hold no game state: the caller passes what the engine would
//! know (the spawn count, the challenge for an address, whether the client has the map), and
//! builds and sends what the answer names. The netchan is set up by the caller when told to
//! ([`client::Out::SetupNetchan`], [`server::Accepted`]); messages inside it are
//! [`csrs_msg`]'s.
//!
//! **Parity and defects.** The machines reproduce how the engine *reacts*, including reactions
//! that look like defects; those are marked "kept, possible defect" where they occur
//! ([`server::Reply::ResourcesAlreadySent`], the client's duplicate `client_connect`, the map CRC
//! of a damaged BSP). They never *produce* a defective message: every message they name is one the
//! engine sends in normal operation, and the formats in [`oob`] are the senders' own.

#![forbid(unsafe_code)]
pub mod client;
pub mod cmd;
pub mod map_crc;
pub mod oob;
pub mod server;
