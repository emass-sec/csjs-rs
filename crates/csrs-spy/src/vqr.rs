// SPDX-License-Identifier: GPL-3.0-or-later
//! Random visibility queries (S4 task 5c), format **`CSRSVQ01`** (`vis-random.bin`): the engine's answers to
//! `pfnSetFatPVS`, `pfnSetFatPAS` and `pfnCheckVisibility`, the PVS leafs and headnode the engine gave every
//! entity when it linked it (`SV_FindTouchedLeafs`, `sv_world.c:581-618`, `SV_LinkEdict` `:627-652`), and the
//! leafs it gives a probe entity the spy links at generated boxes. The visibility oracle for `csrs-world`.
//!
//! Stream: `CSRSVQ01`, then chunks as in `CSRSWQ01` (`u16 kind`, `u32 length`, payload; little-endian; unknown kinds
//! are skipped by length). An entity is its edict index (-1 for none). This module is target-independent.

use crate::pmq::{Dec, Enc};

pub const MAGIC: &[u8; 8] = b"CSRSVQ01";

/// `MAX_ENT_LEAFS_16` (`engine/edict.h:20`): the leaf slots of an edict on a BSP30 map.
pub const MAX_ENT_LEAFS: usize = 48;

pub mod kind {
    /// Text `key=value` lines.
    pub const STREAM_INFO: u16 = 0x01;
    /// An entity's link state ([`EntLeafs`]): the snapshot of every entity in use, before any query.
    pub const ENT: u16 = 0x60;
    /// One `pfnSetFatPVS`/`pfnSetFatPAS` call ([`FatSet`]).
    pub const FAT_SET: u16 = 0x62;
    /// One `pfnCheckVisibility` call ([`CheckVis`]).
    pub const CHECK_VIS: u16 = 0x64;
    /// The probe entity linked once ([`Probe`]).
    pub const PROBE: u16 = 0x66;
}

/// `edict_t::headnode`, `num_leafs` and `leafnums16` (`engine/edict.h:30-38`): what the engine keeps for visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leafs {
    pub headnode: i32,
    pub num_leafs: i32,
    pub leafnums: [i16; MAX_ENT_LEAFS],
}

impl Default for Leafs {
    fn default() -> Self {
        Leafs { headnode: -1, num_leafs: 0, leafnums: [0; MAX_ENT_LEAFS] }
    }
}

impl Leafs {
    fn enc(&self, e: &mut Enc) {
        e.i32(self.headnode).i32(self.num_leafs);
        for l in self.leafnums {
            e.u16(l as u16);
        }
    }
    fn dec(d: &mut Dec) -> Option<Leafs> {
        let mut l = Leafs { headnode: d.i32()?, num_leafs: d.i32()?, leafnums: [0; MAX_ENT_LEAFS] };
        for x in l.leafnums.iter_mut() {
            *x = d.u16()? as i16;
        }
        Some(l)
    }
}

/// An entity as the visibility code reads it, and the leafs the engine stored for it.
#[derive(Clone, Debug, PartialEq)]
pub struct EntLeafs {
    pub index: i32,
    pub serial: i32,
    pub modelindex: i32,
    pub movetype: i32,
    pub flags: i32,
    pub aiment: i32,
    pub owner: i32,
    pub absmin: [f32; 3],
    pub absmax: [f32; 3],
    pub leafs: Leafs,
}

impl EntLeafs {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.i32(self.index).i32(self.serial).i32(self.modelindex).i32(self.movetype).i32(self.flags).i32(self.aiment).i32(self.owner);
        e.vec3(self.absmin).vec3(self.absmax);
        self.leafs.enc(&mut e);
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<EntLeafs> {
        let mut d = Dec(p);
        Self::dec(&mut d)
    }
    fn dec(d: &mut Dec) -> Option<EntLeafs> {
        let v3 = |d: &mut Dec| -> Option<[f32; 3]> { Some([d.f32()?, d.f32()?, d.f32()?]) };
        Some(EntLeafs {
            index: d.i32()?,
            serial: d.i32()?,
            modelindex: d.i32()?,
            movetype: d.i32()?,
            flags: d.i32()?,
            aiment: d.i32()?,
            owner: d.i32()?,
            absmin: v3(d)?,
            absmax: v3(d)?,
            leafs: Leafs::dec(d)?,
        })
    }
}

/// One fat set: the point (`None`: a null pointer), PVS or PAS, and the `visbytes` bytes the engine wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct FatSet {
    pub ordinal: u32,
    pub phs: bool,
    pub org: Option<[f32; 3]>,
    pub bytes: Vec<u8>,
}

impl FatSet {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.u32(self.ordinal).u8(u8::from(self.phs)).opt_vec3(self.org).u32(self.bytes.len() as u32).bytes(&self.bytes);
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<FatSet> {
        let mut d = Dec(p);
        let ordinal = d.u32()?;
        let phs = d.u8()? != 0;
        let org = match d.u8()? {
            0 => None,
            _ => Some([d.f32()?, d.f32()?, d.f32()?]),
        };
        let n = d.u32()? as usize;
        Some(FatSet { ordinal, phs, org, bytes: d.take(n)?.to_vec() })
    }
}

/// One `pfnCheckVisibility(ent, set)`: the set is a [`FatSet`] ordinal, or -1 for a null `pset`. The engine may
/// write into the entity it tests (the headnode path caches the leaf it found, `sv_game.c:4346-4351`), and into
/// the owner instead for a beam (`FL_CUSTOMENTITY`), so the states of both after the call are recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckVis {
    pub ordinal: u32,
    pub ent: i32,
    pub set: i32,
    pub result: i32,
    pub after: EntLeafs,
    pub owner_after: Option<EntLeafs>,
}

impl CheckVis {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.u32(self.ordinal).i32(self.ent).i32(self.set).i32(self.result);
        e.bytes(&self.after.encode());
        match &self.owner_after {
            Some(o) => e.u8(1).bytes(&o.encode()),
            None => e.u8(0),
        };
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<CheckVis> {
        let mut d = Dec(p);
        let (ordinal, ent, set, result) = (d.u32()?, d.i32()?, d.i32()?, d.i32()?);
        let after = EntLeafs::dec(&mut d)?;
        let owner_after = match d.u8()? {
            0 => None,
            _ => Some(EntLeafs::dec(&mut d)?),
        };
        Some(CheckVis { ordinal, ent, set, result, after, owner_after })
    }
}

/// The probe linked once: what the spy set (origin, size, move type, aiment) and the entity as the engine left it.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub ordinal: u32,
    pub origin: [f32; 3],
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub ent: EntLeafs,
}

impl Probe {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.u32(self.ordinal).vec3(self.origin).vec3(self.mins).vec3(self.maxs).bytes(&self.ent.encode());
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<Probe> {
        let mut d = Dec(p);
        let v3 = |d: &mut Dec| -> Option<[f32; 3]> { Some([d.f32()?, d.f32()?, d.f32()?]) };
        Some(Probe { ordinal: d.u32()?, origin: v3(&mut d)?, mins: v3(&mut d)?, maxs: v3(&mut d)?, ent: EntLeafs::dec(&mut d)? })
    }
}

/// Everything in one stream, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Info(String),
    Ent(EntLeafs),
    FatSet(FatSet),
    CheckVis(CheckVis),
    Probe(Probe),
}

pub fn read(stream: &[u8]) -> Result<Vec<Item>, String> {
    let mut rest = stream.strip_prefix(MAGIC.as_slice()).ok_or("not a CSRSVQ01 stream")?;
    let mut out = Vec::new();
    while !rest.is_empty() {
        if rest.len() < 6 {
            return Err("truncated chunk header".into());
        }
        let k = u16::from_le_bytes([rest[0], rest[1]]);
        let n = u32::from_le_bytes([rest[2], rest[3], rest[4], rest[5]]) as usize;
        let p = rest.get(6..6 + n).ok_or("truncated chunk")?;
        rest = &rest[6 + n..];
        let bad = |what: &str| format!("bad {what} chunk");
        out.push(match k {
            kind::STREAM_INFO => Item::Info(String::from_utf8_lossy(p).into_owned()),
            kind::ENT => Item::Ent(EntLeafs::decode(p).ok_or_else(|| bad("ENT"))?),
            kind::FAT_SET => Item::FatSet(FatSet::decode(p).ok_or_else(|| bad("FAT_SET"))?),
            kind::CHECK_VIS => Item::CheckVis(CheckVis::decode(p).ok_or_else(|| bad("CHECK_VIS"))?),
            kind::PROBE => Item::Probe(Probe::decode(p).ok_or_else(|| bad("PROBE"))?),
            _ => continue,
        });
    }
    Ok(out)
}

/// Offsets from a node plane at which the plane-boundary points are placed: on it, around the float noise, and
/// around `FATPVS_RADIUS` (8, `mod_local.h:31`), where `Mod_FatPVS_RecursiveBSPNode` switches between one side and
/// both (`d > radius`, `d < -radius`).
pub const PLANE_OFFSETS: [f32; 13] = [0.0, 0.001, -0.001, 0.5, -0.5, 7.999, -7.999, 8.0, -8.0, 8.001, -8.001, 16.0, -16.0];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pmq;

    #[test]
    fn every_chunk_round_trips() {
        let mut leafs = Leafs { num_leafs: 3, ..Leafs::default() };
        leafs.leafnums[..3].copy_from_slice(&[4, -1, 300]);
        let ent = EntLeafs { index: 7, serial: 2, modelindex: 1, movetype: 12, flags: 8, aiment: -1, owner: 3, absmin: [1.0, -2.0, 3.5], absmax: [4.0; 3], leafs };
        let items = vec![
            Item::Info("format=1\n".into()),
            Item::Ent(ent.clone()),
            Item::FatSet(FatSet { ordinal: 0, phs: true, org: None, bytes: vec![0xff, 0, 1] }),
            Item::FatSet(FatSet { ordinal: 1, phs: false, org: Some([0.5, 1.0, -8.0]), bytes: vec![] }),
            Item::CheckVis(CheckVis { ordinal: 0, ent: 7, set: -1, result: 2, after: ent.clone(), owner_after: Some(ent.clone()) }),
            Item::Probe(Probe { ordinal: 0, origin: [1.0; 3], mins: [-1.0; 3], maxs: [2.0; 3], ent }),
        ];
        let mut s = MAGIC.to_vec();
        for it in &items {
            let (k, p) = match it {
                Item::Info(t) => (kind::STREAM_INFO, t.as_bytes().to_vec()),
                Item::Ent(e) => (kind::ENT, e.encode()),
                Item::FatSet(f) => (kind::FAT_SET, f.encode()),
                Item::CheckVis(c) => (kind::CHECK_VIS, c.encode()),
                Item::Probe(p) => (kind::PROBE, p.encode()),
            };
            pmq::chunk(&mut s, k, &p);
        }
        pmq::chunk(&mut s, 0x7777, b"unknown kinds are skipped");
        assert_eq!(read(&s).unwrap(), items);
    }
}
