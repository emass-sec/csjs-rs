// SPDX-License-Identifier: GPL-3.0-or-later
//! Random world queries (S4 task 2c), format **`CSRSWQ01`** (`sv-random.bin`): queries asked through the
//! engine functions the **game library** uses (`pfnTraceLine`, `pfnTraceHull`, `pfnTraceModel`,
//! `pfnTraceTexture`, `pfnPointContents`, the engine's `SV_Move` path), with the engine's answers, plus a
//! snapshot of every entity in use when they were asked. It is the collision oracle for `csrs-world`
//! alongside the movement recordings (`pmq.rs`), whose pmove-side random queries go to a v2 stream
//! (`pmove-random.bin`, synthetic calls with entry 2).
//!
//! Stream: `CSRSWQ01`, then chunks as in v2 (`u16 kind`, `u32 length`, payload; little-endian; unknown
//! kinds are skipped by length). Raw structs are i386 layouts. Pointers are never stored as such: an
//! entity is its edict index (-1 for null). Specification: `docs/s4-results.md`, task 2c.
//! This module is target-independent: the encoder, the decoder and the query generator's random numbers.

use crate::pmq::{Dec, Enc};

pub const MAGIC: &[u8; 8] = b"CSRSWQ01";

/// Chunk kinds.
pub mod kind {
    /// Text `key=value` lines: format, reference build, map, seed, layout sizes, counts.
    pub const STREAM_INFO: u16 = 0x01;
    /// One entity in use: i32 index, i32 serialnumber, str classname, str model, u16 length + raw `entvars_t`.
    /// Pointers inside the raw bytes are the recording process's and only identities.
    pub const EDICT: u16 = 0x50;
    /// One query: u32 ordinal, u8 kind ([`SvKind`]), u16 length + args, u16 length + result.
    pub const SV_QUERY: u16 = 0x52;
    /// The engine's area tree as it stands (`areanode_t`, `engine/physint.h:57-65`): u8 node count, then per
    /// node i32 axis, f32 dist, i32 child indices (-1 for none), and three lists (trigger, solid, portal),
    /// each a u16 count of i32 edict indices in the engine's list order (head to tail). Written after the
    /// edict snapshot and again after the last query (the queries must leave it unchanged). Added 2026-12;
    /// older streams lack it.
    pub const AREA_LINKS: u16 = 0x54;
    /// One call of the game's `SV_StudioSetupBones` during a random-query session ([`BonesRec`]), written just before
    /// the query whose engine call caused it, in `sv-random.bin` and in `pmove-random.bin` (inside the call, before the
    /// `QUERY` chunk). Added 2026-12 (S4 task 4, part 2); older streams lack it, readers skip it.
    pub const STUDIO_BONES: u16 = 0x56;
}

/// One `SV_StudioSetupBones` call: its arguments as the engine passed them, and the bone matrices the game wrote.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BonesRec {
    /// `model_t::name`.
    pub model: Vec<u8>,
    pub frame: f32,
    pub sequence: i32,
    pub angles: [f32; 3],
    pub origin: [f32; 3],
    pub controller: [u8; 4],
    pub blending: [u8; 2],
    pub ibone: i32,
    /// The edict's index, -1 for none, -2 for a pointer outside the edict array.
    pub edict: i32,
    /// `numbones` 3x4 matrices, row by row (`float[3][4]`).
    pub bones: Vec<f32>,
}

impl BonesRec {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.str(Some(&self.model)).f32(self.frame).i32(self.sequence);
        for x in self.angles.iter().chain(&self.origin) {
            e.f32(*x);
        }
        e.bytes(&self.controller).bytes(&self.blending).i32(self.ibone).i32(self.edict);
        e.u16((self.bones.len() / 12) as u16);
        for x in &self.bones {
            e.f32(*x);
        }
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<BonesRec> {
        let mut d = Dec(p);
        let model = d.str()?.unwrap_or(&[]).to_vec();
        let (frame, sequence) = (d.f32()?, d.i32()?);
        let angles = [d.f32()?, d.f32()?, d.f32()?];
        let origin = [d.f32()?, d.f32()?, d.f32()?];
        let c = d.take(4)?;
        let b = d.take(2)?;
        let (ibone, edict) = (d.i32()?, d.i32()?);
        let n = d.u16()? as usize;
        let mut bones = Vec::with_capacity(n * 12);
        for _ in 0..n * 12 {
            bones.push(d.f32()?);
        }
        d.0.is_empty().then_some(BonesRec { model, frame, sequence, angles, origin, controller: [c[0], c[1], c[2], c[3]], blending: [b[0], b[1]], ibone, edict, bones })
    }
}

/// One area node from an [`kind::AREA_LINKS`] chunk.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct AreaNodeRec {
    pub axis: i32,
    pub dist: f32,
    pub children: [i32; 2],
    /// trigger, solid, portal: edict indices head to tail.
    pub lists: [Vec<i32>; 3],
}

pub fn encode_area(nodes: &[AreaNodeRec]) -> Vec<u8> {
    let mut e = Enc::default();
    e.u8(nodes.len() as u8);
    for n in nodes {
        e.i32(n.axis).f32(n.dist).i32(n.children[0]).i32(n.children[1]);
        for l in &n.lists {
            e.u16(l.len() as u16);
            for &x in l {
                e.i32(x);
            }
        }
    }
    e.0
}

pub fn decode_area(p: &[u8]) -> Option<Vec<AreaNodeRec>> {
    let mut d = Dec(p);
    let count = d.u8()?;
    let mut out = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let mut n = AreaNodeRec { axis: d.i32()?, dist: d.f32()?, children: [d.i32()?, d.i32()?], ..Default::default() };
        for l in &mut n.lists {
            let k = d.u16()?;
            for _ in 0..k {
                l.push(d.i32()?);
            }
        }
        out.push(n);
    }
    d.0.is_empty().then_some(out)
}

/// `TraceResult` (56 bytes on i386). In a recorded result, `pHit` (offset 48) holds the hit edict's index,
/// not a pointer (-1 = null).
pub const TRACE_RESULT_SIZE: usize = 56;
pub const TR_PHIT: usize = 48;

/// Which engine function a query called. Arguments and results:
/// - `TraceLine`: vec3 start, vec3 end, i32 no_monsters, i32 skip (edict index or -1) -> TraceResult
/// - `TraceHull`: vec3 start, vec3 end, i32 no_monsters, i32 hull, i32 skip -> TraceResult
/// - `PointContents`: vec3 point -> i32
/// - `TraceModel`: vec3 start, vec3 end, i32 hull, i32 entity -> TraceResult
/// - `TraceTexture`: i32 entity (-1 = null), vec3 start, vec3 end -> str texture name (0xFFFF = null)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SvKind {
    TraceLine = 1,
    TraceHull = 2,
    PointContents = 3,
    TraceModel = 4,
    TraceTexture = 5,
}

impl SvKind {
    pub fn from_u8(v: u8) -> Option<SvKind> {
        Some(match v {
            1 => SvKind::TraceLine,
            2 => SvKind::TraceHull,
            3 => SvKind::PointContents,
            4 => SvKind::TraceModel,
            5 => SvKind::TraceTexture,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            SvKind::TraceLine => "pfnTraceLine",
            SvKind::TraceHull => "pfnTraceHull",
            SvKind::PointContents => "pfnPointContents",
            SvKind::TraceModel => "pfnTraceModel",
            SvKind::TraceTexture => "pfnTraceTexture",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SvQuery {
    pub ordinal: u32,
    pub kind: SvKind,
    pub args: Vec<u8>,
    pub result: Vec<u8>,
}

impl SvQuery {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.u32(self.ordinal).u8(self.kind as u8);
        e.u16(self.args.len() as u16).bytes(&self.args);
        e.u16(self.result.len() as u16).bytes(&self.result);
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<SvQuery> {
        let mut d = Dec(p);
        let ordinal = d.u32()?;
        let kind = SvKind::from_u8(d.u8()?)?;
        let al = d.u16()? as usize;
        let args = d.take(al)?.to_vec();
        let rl = d.u16()? as usize;
        let result = d.take(rl)?.to_vec();
        Some(SvQuery { ordinal, kind, args, result })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdictRec {
    pub index: i32,
    pub serial: i32,
    pub classname: Option<Vec<u8>>,
    pub model: Option<Vec<u8>>,
    pub entvars: Vec<u8>,
}

impl EdictRec {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.i32(self.index).i32(self.serial).str(self.classname.as_deref()).str(self.model.as_deref());
        e.u16(self.entvars.len() as u16).bytes(&self.entvars);
        e.0
    }
    pub fn decode(p: &[u8]) -> Option<EdictRec> {
        let mut d = Dec(p);
        let index = d.i32()?;
        let serial = d.i32()?;
        let classname = d.str()?.map(<[u8]>::to_vec);
        let model = d.str()?.map(<[u8]>::to_vec);
        let n = d.u16()? as usize;
        let entvars = d.take(n)?.to_vec();
        Some(EdictRec { index, serial, classname, model, entvars })
    }
}

/// What a stream holds, after a structural check: ordinals consecutive from 0, every kind known.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Contents {
    pub info: Vec<String>,
    pub edicts: Vec<EdictRec>,
    pub queries: Vec<SvQuery>,
    /// Every AREA_LINKS chunk, in stream order (two in a stream that has them: before and after the queries).
    pub areas: Vec<Vec<AreaNodeRec>>,
    /// STUDIO_BONES records by the ordinal of the query they precede (the query whose engine call made them).
    pub bones: std::collections::BTreeMap<u32, Vec<BonesRec>>,
}

pub fn read(stream: &[u8]) -> Result<Contents, String> {
    let rest = stream.strip_prefix(MAGIC.as_slice()).ok_or("missing CSRSWQ01 magic")?;
    let mut c = Contents::default();
    let mut at = 0usize;
    while at < rest.len() {
        if rest.len() - at < 6 {
            return Err(format!("truncated chunk head at byte {}", at + 8));
        }
        let k = u16::from_le_bytes([rest[at], rest[at + 1]]);
        let n = u32::from_le_bytes(rest[at + 2..at + 6].try_into().unwrap()) as usize;
        let p = rest.get(at + 6..at + 6 + n).ok_or(format!("truncated chunk at byte {}", at + 8))?;
        at += 6 + n;
        match k {
            kind::STREAM_INFO => c.info.extend(String::from_utf8_lossy(p).lines().map(String::from)),
            kind::EDICT => c.edicts.push(EdictRec::decode(p).ok_or("bad EDICT chunk")?),
            kind::AREA_LINKS => c.areas.push(decode_area(p).ok_or("bad AREA_LINKS chunk")?),
            kind::STUDIO_BONES => {
                let b = BonesRec::decode(p).ok_or("bad STUDIO_BONES chunk")?;
                c.bones.entry(c.queries.len() as u32).or_default().push(b);
            }
            kind::SV_QUERY => {
                let q = SvQuery::decode(p).ok_or("bad SV_QUERY chunk")?;
                if q.ordinal as usize != c.queries.len() {
                    return Err(format!("query ordinal {}, expected {}", q.ordinal, c.queries.len()));
                }
                c.queries.push(q);
            }
            _ => {}
        }
    }
    Ok(c)
}

/// The generator's random numbers: SplitMix64, so a seed reproduces the same query list on any target.
/// The queries are recorded in full, so a reader never needs to regenerate them.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1), 24 random bits, exact in f32.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    pub fn below(&mut self, n: u32) -> u32 {
        (((self.next_u64() >> 32) * u64::from(n)) >> 32) as u32
    }
    /// A direction: uniform on the sphere, or (one time in eight) along an axis, which hits planes
    /// exactly side-on and exercises the axial plane types.
    pub fn direction(&mut self) -> [f32; 3] {
        if self.below(8) == 0 {
            let mut d = [0.0; 3];
            d[self.below(3) as usize] = if self.below(2) == 0 { 1.0 } else { -1.0 };
            return d;
        }
        loop {
            let v = [self.range(-1.0, 1.0), self.range(-1.0, 1.0), self.range(-1.0, 1.0)];
            let l2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            if l2 > 1e-4 && l2 <= 1.0 {
                let l = l2.sqrt();
                return [v[0] / l, v[1] / l, v[2] / l];
            }
        }
    }
    /// A length from 1 to 4096 units, uniform in its logarithm, so short and long traces are equally common.
    pub fn length(&mut self) -> f32 {
        (self.range(0.0, 12.0)).exp2()
    }
}

/// Distances from a hit surface at which the near-surface queries start: around `DIST_EPSILON` (0.03125)
/// and the other thresholds of the hull check, where the last bits decide the answer.
pub const NEAR_SURFACE: [f32; 11] = [0.0, 0.001, 0.01, 0.03, 0.031_25, 0.0313, 0.04, 0.1, 0.5, 1.0, 2.0];

pub fn add(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pmq::chunk;

    #[test]
    fn query_and_edict_round_trip_through_a_stream() {
        let q = SvQuery { ordinal: 0, kind: SvKind::TraceHull, args: vec![1, 2, 3], result: vec![9; TRACE_RESULT_SIZE] };
        let e = EdictRec { index: 3, serial: 7, classname: Some(b"func_door".to_vec()), model: None, entvars: vec![5; 16] };
        let mut s = MAGIC.to_vec();
        chunk(&mut s, kind::STREAM_INFO, b"format=1\nmap=test\n");
        chunk(&mut s, kind::EDICT, &e.encode());
        chunk(&mut s, kind::SV_QUERY, &q.encode());
        let area = vec![AreaNodeRec { axis: 0, dist: 1.5, children: [1, -1], lists: [vec![], vec![4, 2], vec![9]] }];
        chunk(&mut s, kind::AREA_LINKS, &encode_area(&area));
        let bones = BonesRec { model: b"models/player.mdl".to_vec(), frame: 1.5, sequence: 4, angles: [1.0, 2.0, 3.0], origin: [4.0; 3], controller: [1, 2, 3, 4], blending: [5, 6], ibone: -1, edict: 2, bones: vec![0.25; 24] };
        chunk(&mut s, kind::STUDIO_BONES, &bones.encode());
        chunk(&mut s, 0x7777, b"unknown kinds are skipped");
        let c = read(&s).unwrap();
        assert_eq!(c.areas, vec![area]);
        assert_eq!(c.bones.get(&1), Some(&vec![bones]), "attached to the query that follows");
        assert_eq!(c.info, vec!["format=1", "map=test"]);
        assert_eq!(c.edicts, vec![e]);
        assert_eq!(c.queries, vec![q]);
    }

    #[test]
    fn read_rejects_gaps_bad_kinds_and_truncation() {
        let q = |o| SvQuery { ordinal: o, kind: SvKind::PointContents, args: vec![], result: vec![] }.encode();
        let mut s = MAGIC.to_vec();
        chunk(&mut s, kind::SV_QUERY, &q(1));
        assert!(read(&s).unwrap_err().contains("ordinal 1"));
        let mut s = MAGIC.to_vec();
        let mut bad = q(0);
        bad[4] = 99;
        chunk(&mut s, kind::SV_QUERY, &bad);
        assert!(read(&s).is_err());
        let mut s = MAGIC.to_vec();
        chunk(&mut s, kind::SV_QUERY, &q(0));
        s.pop();
        assert!(read(&s).unwrap_err().contains("truncated"));
        assert!(read(b"CSRSPM02").is_err());
    }

    #[test]
    fn generator_is_reproducible_and_in_range() {
        let (mut a, mut b) = (Rng::new(42), Rng::new(42));
        for _ in 0..10_000 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut r = Rng::new(1);
        let mut axial = 0;
        for _ in 0..10_000 {
            let u = r.unit();
            assert!((0.0..1.0).contains(&u));
            assert!(r.below(7) < 7);
            let l = r.length();
            assert!((1.0..=4096.0).contains(&l));
            let d = r.direction();
            let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((n - 1.0).abs() < 1e-5);
            axial += d.iter().filter(|c| c.abs() == 1.0).count();
        }
        assert!((1000..1500).contains(&axial), "axial directions: {axial}");
    }
}
