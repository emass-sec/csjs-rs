// SPDX-License-Identifier: GPL-3.0-or-later
//! The native host (S4 task 5c): everything the engine core leaves outside, so the core stays free of operating
//! system calls (and can run in a browser or a test unchanged).
//! - [`files`]: game files from a directory tree searched as the engine searches it (`cstrike`, then `valve`),
//!   with the game-data root checked before anything loads;
//! - [`ws`]: a WebSocket listener with the engine's framing, one binary message per datagram, as a
//!   [`csrs_engine::net::Transport`];
//! - [`clock`]: the monotonic clock the host loop reads;
//! - [`server`]: loading a map and running the host loop.
//!
//! Binaries: `csrs-server` (serves a map with a native game) and `csrs-probe` (the headless client over a
//! WebSocket, for the reference comparison).
#![forbid(unsafe_code)]

pub mod clock;
pub mod files;
pub mod record;
pub mod server;
pub mod ws;
