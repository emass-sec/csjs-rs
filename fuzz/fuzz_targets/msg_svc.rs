// SPDX-License-Identifier: GPL-3.0-or-later
//! Server messages read in order (`CL_ParseServerMessage`), by a fresh client or by one that has
//! read the synthetic sign-on (delta tables, user messages, baselines in force). Every message
//! read re-encodes to exactly its bits with the context in force.
#![no_main]
use csrs_msg::client::ClientState;
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

static SIGNED_ON: OnceLock<ClientState> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    let mut st = if mode & 1 == 0 { ClientState::new() } else { SIGNED_ON.get_or_init(common::signed_on_client).clone() };
    st.begin(u32::from(mode >> 1));
    common::read_svc_checked(&mut st, rest, 0, rest.len() * 8);
    // A second message on the same state, as the next packet would be read.
    st.begin(u32::from(mode >> 1) + 1);
    common::read_svc_checked(&mut st, rest, 0, rest.len() * 8);
});
