// SPDX-License-Identifier: GPL-3.0-or-later
//! The handshake's text layer on any bytes: both datagram parsers (a parsed datagram writes back to
//! one that parses the same), the server's answer, the command tokenizer and command-buffer split,
//! `Info_IsValid`, and the map CRC on a byte string taken as a BSP.
#![no_main]
use csrs_signon::oob::{ClientOob, ServerOob, HEADER};
use csrs_signon::server::{self, OobAnswer, Placement, Policy};
use csrs_signon::{cmd, map_crc};
use libfuzzer_sys::fuzz_target;

struct P;
impl Policy for P {
    fn challenge_valid(&self, c: i32) -> bool {
        c == 7
    }
    fn placement(&self) -> Placement {
        Placement::New
    }
    fn password(&self) -> Option<&str> {
        Some("pw")
    }
}

fuzz_target!(|data: &[u8]| {
    let mut d = HEADER.to_vec();
    d.extend_from_slice(data);
    if let Some(m) = ClientOob::parse(&d) {
        // Only what a client sends is written back (`Connect::sendable`); a `%` is sent as is
        // and read as `.`, so it does not come back the same either.
        // The writer refuses exactly the unsendable ones, in every build.
        let sendable = !matches!(&m, ClientOob::Connect(c) if !c.sendable());
        assert_eq!(m.encode().is_ok(), sendable, "encode refuses exactly the unsendable");
        let percent = matches!(&m, ClientOob::Connect(c) if c.protinfo.contains('%') || c.userinfo.contains('%'));
        if let (Ok(d), false) = (m.encode(), percent) {
            assert_eq!(ClientOob::parse(&d).as_ref(), Some(&m), "client datagram re-parses");
        }
        match server::on_oob(&m, 7, true, &P) {
            OobAnswer::Send(v) => {
                for s in v {
                    assert_eq!(ServerOob::parse(&s.encode().expect("the server's answers are sendable")).as_ref(), Some(&s), "server answer re-parses");
                }
            }
            OobAnswer::Accept(a) => assert_eq!(ServerOob::parse(&a.reply.encode().expect("the reply is sendable")).as_ref(), Some(&a.reply)),
            OobAnswer::TestPacket { size } => assert!((509..=1400).contains(&size)),
            OobAnswer::Info | OobAnswer::None => {}
        }
    }
    if let Some(m) = ServerOob::parse(&d) {
        // Written only when sendable, and then it reads back the same.
        if let Ok(e) = m.encode() {
            assert_eq!(ServerOob::parse(&e).as_ref(), Some(&m), "server datagram re-parses");
        }
    }
    let toks = cmd::tokenize(data);
    assert!(toks.len() <= 80, "MAX_CMD_TOKENS");
    for line in cmd::lines(data) {
        let _ = cmd::name(&line);
    }
    let _ = server::info_valid(&String::from_utf8_lossy(data));
    let _ = map_crc::map_crc(data);
});
