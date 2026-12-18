// SPDX-License-Identifier: GPL-3.0-or-later
//! `delta.lst` parsing (`Delta_ParseTable`) on any text; a parsed set of tables survives its own
//! `svc_deltatable` description, read back the way the client reads it.
#![no_main]
use csrs_bitio::{BitReader, BitWriter};
use csrs_msg::client::ClientState;
use csrs_msg::svc::Svc;
use csrs_msg::Step;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(t) = csrs_delta::Tables::from_delta_lst(data) else { return };
    let mut w = BitWriter::new(1 << 20);
    t.write_description(&mut w);
    if w.overflowed() {
        return;
    }
    let n = w.pos();
    let d = w.finish();
    let mut st = ClientState::new();
    st.begin(0);
    let mut r = BitReader::with_bits(&d, n);
    loop {
        match st.read(&mut r) {
            Step::Msg(m) => assert!(matches!(m.msg, Svc::DeltaTable(_)), "only delta tables"),
            Step::End { .. } => break,
            Step::Err(e) => panic!("own description refused: {e:?}"),
        }
    }
});
