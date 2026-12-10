// SPDX-License-Identifier: GPL-3.0-or-later
//! The client's receive path end to end: server datagrams (length-prefixed) into a netchan with
//! the cookie, the packet's message then any reassembled fragment buffer (LZSS) read in order by
//! one `ClientState`, every message re-encoded bit for bit, and the sign-on events fed to a client
//! machine that has just connected. Seeds are a synthetic sign-on and frames sent by
//! csrs-netchan's own sender.
#![no_main]
use csrs_msg::client::ClientState;
use csrs_netchan::chan::Sock;
use csrs_signon::client::{Client, Local, SignonEvent, State};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut ch = common::chan(Sock::Client, true);
    let mut st = ClientState::new();
    let mut cl = Client::new(common::signon::config());
    cl.state = State::Connected(csrs_signon::client::Signon { signon: 0, servercount: None, cookie: Some(common::COOKIE) });
    let local = Local { map_crc: None, missing_resources: false };
    for d in common::datagrams(data) {
        let Ok(a) = ch.process(d) else { continue };
        let seq = ch.incoming_sequence;
        let mut bufs = Vec::new();
        if let Some(m) = a.message {
            bufs.push((m.data, m.start_bit, m.end_bit));
        }
        while let Some(r) = ch.copy_normal_fragments() {
            if let Ok(asm) = r {
                let n = asm.data.len() * 8;
                bufs.push((asm.data, 0, n));
            }
        }
        for (b, s, e) in bufs {
            st.begin(seq);
            for m in common::read_svc_checked(&mut st, &b, s, e) {
                if let Some(ev) = SignonEvent::from_svc(&m) {
                    let out = cl.on_svc(&ev, &local);
                    assert!(out.len() < 64);
                }
            }
        }
    }
});
