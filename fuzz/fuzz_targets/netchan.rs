// SPDX-License-Identifier: GPL-3.0-or-later
//! Datagrams (length-prefixed, see `common::datagrams`) into a netchan, client or server side,
//! with or without the cookie, then fragment reassembly and LZSS; plus the split-packet
//! reassembler and the header parser on each datagram.
#![no_main]
use csrs_netchan::chan::{Sock, NET_MAX_MESSAGE};
use csrs_netchan::packet::{self, Layout};
use csrs_netchan::split::Reassembler;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    let sock = if mode & 1 == 0 { Sock::Client } else { Sock::Server };
    let mut c = common::chan(sock, mode & 2 != 0);
    let mut split = Reassembler::default();
    for d in common::datagrams(rest) {
        let _ = packet::classify(d);
        for (cookie, qport) in [(false, false), (false, true), (true, false), (true, true)] {
            let layout = Layout { cookie, qport };
            let h = packet::parse_header(d, layout);
            if packet::validate(&h, d.len() * 8) {
                let _ = packet::split_fragments(d, &h);
            }
        }
        if let Ok(Some(whole)) = split.push(d, 1400) {
            assert!(whole.len() <= csrs_netchan::split::BUFFER);
        }
        if let Ok(a) = c.process(d) {
            if let Some(m) = a.message {
                assert!(m.start_bit <= m.end_bit && m.end_bit <= m.data.len() * 8, "message bits inside the data");
            }
        }
        while let Some(r) = c.copy_normal_fragments() {
            if let Ok(asm) = r {
                assert!(asm.data.len() <= NET_MAX_MESSAGE, "reassembled size bounded");
            }
        }
        let _ = c.take_stream(1);
    }
});
