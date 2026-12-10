// SPDX-License-Identifier: GPL-3.0-or-later
//! Client messages read in order (`SV_ExecuteClientMessage`) with the synthetic tables and
//! resource list; every message read re-encodes to exactly its bits.
#![no_main]
use csrs_msg::server::ServerState;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

static SERVER: OnceLock<ServerState> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let mut sv = SERVER.get_or_init(common::server_state).clone();
    common::read_clc_checked(&mut sv, data, 0, data.len() * 8);
});
