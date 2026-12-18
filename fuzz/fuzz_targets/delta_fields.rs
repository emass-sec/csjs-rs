// SPDX-License-Identifier: GPL-3.0-or-later
//! Delta field decoding (`Delta_ReadField` over a table) for each table of the synthetic
//! `delta.lst`, from a zero or a random-filled base; what was read re-encodes bit for bit.
#![no_main]
use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::codec::{self, DeltaType, MAX_ENTITY_BITS};
use csrs_delta::{layout, StructId, TableId};
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

static TABLES: OnceLock<csrs_delta::Tables> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let t = TABLES.get_or_init(common::tables);
    let Some((&mode, rest)) = data.split_first() else { return };
    let id = TableId::ALL[mode as usize % TableId::ALL.len()];
    let sid = match id {
        TableId::Event => StructId::Event,
        TableId::MoveVars => StructId::MoveVars,
        TableId::UserCmd => StructId::UserCmd,
        TableId::ClientData => StructId::ClientData,
        TableId::WeaponData => StructId::WeaponData,
        _ => StructId::EntityState,
    };
    let size = layout(sid).size;
    // The base: zeros, or the first bytes of the input repeated (bit 3 of the mode).
    let from: Vec<u8> = if mode & 8 != 0 && !rest.is_empty() { rest.iter().cycle().take(size).copied().collect() } else { vec![0; size] };
    let timebase = f64::from(mode >> 4);
    let mut to = from.clone();
    let mut r = BitReader::new(rest);
    if let Ok(sent) = codec::read_fields(&mut r, &t[id], &from, &mut to, timebase) {
        let n = r.pos();
        let mut w = BitWriter::new(rest.len() + 64);
        codec::write_sent(&mut w, &t[id], &sent);
        assert_eq!(w.pos(), n, "re-encoded length");
        assert_eq!(common::masked(&w.finish(), n), common::bits(rest, 0, n), "re-encoded bits");
    }
    assert_eq!(to.len(), size);
    // A whole entity update, as `svc_packetentities` carries it after the number.
    if matches!(sid, StructId::EntityState) {
        let delta = [DeltaType::Entity, DeltaType::Player, DeltaType::Static][mode as usize % 3];
        let mut r = BitReader::new(rest);
        let mut to = Vec::new();
        let number = i32::from(mode) * 7 % 2048;
        if let Ok((u, _)) = codec::read_entity(&mut r, t, &from, &mut to, number, delta, timebase, 2048, &mut |_| None) {
            let n = r.pos();
            let mut w = BitWriter::new(rest.len() + 64);
            codec::write_entity_update(&mut w, t, number, &u);
            assert_eq!(w.pos(), n + MAX_ENTITY_BITS as usize, "re-encoded entity length");
            let out = w.finish();
            assert_eq!(common::bits(&out, MAX_ENTITY_BITS as usize, n + MAX_ENTITY_BITS as usize), common::bits(rest, 0, n), "re-encoded entity bits");
            assert_eq!(to.len(), size);
        }
    }
});
