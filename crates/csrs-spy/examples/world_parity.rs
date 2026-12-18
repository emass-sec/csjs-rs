// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 4: `csrs-world` against the SSE2 engine. Every world query a recording holds is asked again of
//! `csrs-world` and the answer compared with the engine's, field by field, floats by bits.
//!
//!   world_parity --bsp <map.bsp> [--pm <pmove-v2.bin | pmove-random.bin>]... [--sv <sv-random.bin>]...
//!                [--out <report.md>] [--examples <n>]
//!
//! - `--pm`: movement streams (format v2, `pmq.rs`): `PM_PlayerTrace`, `PM_TestPlayerPosition`,
//!   `PM_PointContents`, `PM_HullForBsp`, `PM_HullPointContents`, `PM_TraceModel`, `PM_TraceTexture`,
//!   `PM_GetModelType`, `PM_GetModelBounds`, in the call's own physent lists and `usehull`.
//! - `--sv`: the game library's queries (format `CSRSWQ01`, `wqr.rs`), against the entity snapshot.
//! - `--game <dir>`: the game data (`cstrike/`, `valve/`), read for studio model header flags only.
//!
//! A query `csrs-world` declines (`Error::Unsupported`: studio hitboxes until that step) is counted as
//! deferred, never as equal. Exit 1 on any difference or refusal. The report holds counts and field names
//! only (no map content).
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use csrs_bsp::{LoadOptions, PlayerHulls as BspHulls};
use csrs_spy::pmq::{self, kind, Dec};
use csrs_world::pm::{PhysEnt, PlayerHulls, PmWorld};
use csrs_world::studio::{BoneMatrix, BoneRequest, Bones, Studio, StudioModel, StudioRef};
use std::cell::RefCell;
use std::rc::Rc;
use csrs_spy::wqr::{self, SvKind};
use csrs_world::{consts::Features, Bodies, Body, Error, Map, ModelRef, SvWorld, Trace};

/// The replayed world and its entity table: the queries read the snapshot's bodies through
/// [`csrs_world::Entities`], as the engine reads its store.
struct W {
    sv: SvWorld,
    ents: Bodies,
}

impl std::ops::Deref for W {
    type Target = SvWorld;
    fn deref(&self) -> &SvWorld {
        &self.sv
    }
}

impl W {
    fn body(&self, ent: u32) -> Option<&Body> {
        self.ents.get(ent)
    }
    fn link(&mut self, ent: u32) {
        let b = self.ents.get(ent).cloned();
        self.sv.link(ent, b.as_ref());
    }
}

/// The player hulls after ReGameDLL's `GetHullBounds` (as in `bsp_parity`).
const CS_HULLS: BspHulls = BspHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
};

/// Per query kind: compared, equal, different, deferred (unsupported), refused (malformed or host error).
#[derive(Default, Clone, Copy)]
struct Count {
    compared: u64,
    equal: u64,
    different: u64,
    deferred: u64,
    refused: u64,
}

#[derive(Default)]
struct Report {
    counts: BTreeMap<String, Count>,
    deferred_why: BTreeMap<String, u64>,
    /// Edge cases among the equal answers: what the comparison actually covered.
    coverage: BTreeMap<&'static str, u64>,
    examples: Vec<String>,
    max_examples: usize,
}

impl Report {
    fn note(&mut self, kind: &str, outcome: Result<bool, Error>, what: impl FnOnce() -> String) {
        let c = self.counts.entry(kind.to_string()).or_default();
        match outcome {
            Ok(true) => {
                c.compared += 1;
                c.equal += 1;
            }
            Ok(false) => {
                c.compared += 1;
                c.different += 1;
                if self.examples.len() < self.max_examples {
                    self.examples.push(format!("{kind}: {}", what()));
                }
            }
            Err(Error::Unsupported(why)) => {
                c.deferred += 1;
                *self.deferred_why.entry(format!("{kind}: {why}")).or_default() += 1;
            }
            Err(e) => {
                c.refused += 1;
                if self.examples.len() < self.max_examples {
                    self.examples.push(format!("{kind}: refused: {e}: {}", what()));
                }
            }
        }
    }
    fn bad(&self) -> u64 {
        self.counts.values().map(|c| c.different + c.refused).sum()
    }
}

fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn i32_at(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn v3_at(b: &[u8], o: usize) -> [f32; 3] {
    [f32_at(b, o), f32_at(b, o + 4), f32_at(b, o + 8)]
}
fn vec3(d: &mut Dec) -> Option<[f32; 3]> {
    Some([d.f32()?, d.f32()?, d.f32()?])
}
fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// `pmtrace_t` (68 bytes) as the engine would write `t` with entity index `ent`.
fn pmtrace_bytes(t: &Trace, ent: i32) -> Vec<u8> {
    let mut o = Vec::with_capacity(68);
    for b in [t.allsolid, t.startsolid, t.inopen, t.inwater] {
        o.extend_from_slice(&i32::from(b).to_le_bytes());
    }
    o.extend_from_slice(&t.fraction.to_le_bytes());
    for x in t.endpos.iter().chain(&t.plane.normal) {
        o.extend_from_slice(&x.to_le_bytes());
    }
    o.extend_from_slice(&t.plane.dist.to_le_bytes());
    o.extend_from_slice(&ent.to_le_bytes());
    o.extend_from_slice(&[0u8; 12]); // deltavelocity: zero in a fresh trace
    o.extend_from_slice(&t.hitgroup.to_le_bytes());
    o
}

/// The 52 bytes of `trace_t` before `ent` and after it (`hitgroup`); the `ent` pointer is compared apart.
fn trace_t_fields(t: &Trace) -> Vec<u8> {
    let mut o = pmtrace_bytes(t, 0);
    o.truncate(48);
    o.extend_from_slice(&t.hitgroup.to_le_bytes());
    o
}

fn describe_pmtrace(b: &[u8]) -> String {
    format!(
        "allsolid {} startsolid {} inopen {} inwater {} fraction {:?} endpos {:?} normal {:?} dist {:?} ent {} hitgroup {}",
        i32_at(b, 0),
        i32_at(b, 4),
        i32_at(b, 8),
        i32_at(b, 12),
        f32_at(b, 16),
        v3_at(b, 20),
        v3_at(b, 32),
        f32_at(b, 44),
        i32_at(b, 48),
        i32_at(b, 64)
    )
}

// ---------------------------------------------------------------------------------------------------------
// Movement streams

/// physent_t (i386, 224 bytes) offsets (`crates/csrs-abi/src/layout.rs`).
mod pe {
    pub const SIZE: usize = 224;
    pub const ORIGIN: usize = 36;
    pub const MODEL: usize = 48;
    pub const STUDIOMODEL: usize = 52;
    pub const MINS: usize = 56;
    pub const MAXS: usize = 68;
    pub const ANGLES: usize = 84;
    pub const SOLID: usize = 96;
    pub const SKIN: usize = 100;
    pub const RENDERMODE: usize = 104;
    pub const INFO: usize = 80;
    pub const FRAME: usize = 108;
    pub const SEQUENCE: usize = 112;
    pub const CONTROLLER: usize = 116;
    pub const BLENDING: usize = 120;
}

/// STATE_BEFORE payload offsets: head[592] (origin at 56), cmd[52], nummoveent, numvisent, physinfo[256],
/// movevars[160], player_mins[4][3] and player_maxs[4][3], runfuncs.
const SB_ORIGIN: usize = 56;
const SB_HULLS: usize = 592 + 52 + 4 + 4 + 256 + 160;

struct Call {
    lists: [Vec<PhysEnt>; 3],
    /// Model pointer identities and names, for `PM_GetModelType`/`GetModelBounds`.
    hulls: PlayerHulls,
    origin: [f32; 3],
    synthetic: bool,
    /// Ordinal of a `PM_HullForBsp` query -> (list, index, usehull at entry).
    hull_queries: BTreeMap<i32, (u8, u32, i32)>,
    /// The position of the first `PM_TestPlayerPosition` with a trace in this call (`pmove->origin` there).
    first_test_with_trace: Option<[f32; 3]>,
}

fn model_ref(name: &[u8], ty: i32, map_name: &str) -> Option<ModelRef> {
    if ty != 0 {
        return Some(ModelRef::Other);
    }
    if let Some(n) = name.strip_prefix(b"*") {
        return std::str::from_utf8(n).ok()?.parse().ok().map(ModelRef::Brush);
    }
    (name == format!("maps/{map_name}.bsp").as_bytes()).then_some(ModelRef::Brush(0))
}

fn decode_entities(p: &[u8], map_name: &str, session: Option<&W>) -> Option<(u8, Vec<PhysEnt>)> {
    let mut d = Dec(p);
    let list = d.u8()?;
    let n = d.u32()?;
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let raw = d.take(pe::SIZE)?;
        let name = d.str()?.unwrap_or(&[]);
        let ty = d.i32()?;
        let model = if u32_at(raw, pe::MODEL) == 0 { None } else { model_ref(name, ty, map_name) };
        // `pe->studiomodel` is the entity's studio model: the session's snapshot names it (`pe->info` is the edict).
        // Without a session the model is unknown (flags 0) and hitbox traces are deferred.
        let studio = (u32_at(raw, pe::STUDIOMODEL) != 0).then(|| {
            session.and_then(|w| w.body(u32_at(raw, pe::INFO))).and_then(|b| if let Some(ModelRef::Studio(st)) = b.model { Some(st) } else { None }).unwrap_or_default()
        });
        out.push(PhysEnt {
            origin: v3_at(raw, pe::ORIGIN),
            angles: v3_at(raw, pe::ANGLES),
            mins: v3_at(raw, pe::MINS),
            maxs: v3_at(raw, pe::MAXS),
            solid: i32_at(raw, pe::SOLID),
            skin: i32_at(raw, pe::SKIN),
            rendermode: i32_at(raw, pe::RENDERMODE),
            model,
            studio,
            frame: f32_at(raw, pe::FRAME),
            sequence: i32_at(raw, pe::SEQUENCE),
            controller: [raw[pe::CONTROLLER], raw[pe::CONTROLLER + 1], raw[pe::CONTROLLER + 2], raw[pe::CONTROLLER + 3]],
            blending: [raw[pe::BLENDING], raw[pe::BLENDING + 1]],
        });
    }
    Some((list, out))
}

fn physref(d: &mut Dec) -> Option<(u8, u32)> {
    Some((d.u8()?, d.u32()?))
}

fn pm_stream(map: &Map, map_name: &str, bytes: &[u8], tag: &str, r: &mut Report, session: Option<&W>) {
    assert!(bytes.starts_with(pmq::MAGIC), "{tag}: not a v2 stream");
    let mut call: Option<Call> = None;
    for (k, p) in pmq::chunks(bytes) {
        match k {
            kind::CALL_BEGIN => {
                let mut d = Dec(p);
                let _seq = d.u32();
                let entry = d.u8().unwrap_or(0);
                call = Some(Call {
                    lists: Default::default(),
                    hulls: PlayerHulls { mins: [[0.0; 3]; 4], maxs: [[0.0; 3]; 4] },
                    origin: [0.0; 3],
                    synthetic: entry == 2,
                    hull_queries: BTreeMap::new(),
                    first_test_with_trace: None,
                });
            }
            kind::STATE_BEFORE => {
                let c = call.as_mut().expect("STATE_BEFORE outside a call");
                c.origin = v3_at(p, SB_ORIGIN);
                for h in 0..4 {
                    c.hulls.mins[h] = v3_at(p, SB_HULLS + 12 * h);
                    c.hulls.maxs[h] = v3_at(p, SB_HULLS + 48 + 12 * h);
                }
            }
            kind::ENTITIES => {
                let c = call.as_mut().expect("ENTITIES outside a call");
                let (list, ents) = decode_entities(p, map_name, session).expect("bad ENTITIES chunk");
                c.lists[list as usize] = ents;
            }
            kind::QUERY => {
                let q = pmq::Query::decode(p).expect("bad QUERY");
                let c = call.as_mut().expect("QUERY outside a call");
                pm_query(map, c, &q, tag, r, session.map(|w| (&w.sv.studio, w.ents.bones.as_ref())));
            }
            kind::CALL_END => call = None,
            _ => {}
        }
    }
}

fn pm_query(map: &Map, c: &mut Call, q: &pmq::Query, tag: &str, r: &mut Report, studio: Option<(&Studio, &dyn Bones)>) {
    let bones = studio.map_or(&csrs_world::studio::NoBones as &dyn Bones, |s| s.1);
    let w = PmWorld { map, hulls: &c.hulls, ents: &c.lists[0], usehull: q.usehull, features: Features::default(), studio: studio.map(|s| s.0), bones };
    let mut d = Dec(&q.args);
    let res = &q.result;
    let at = || format!("{tag} ordinal {} usehull {}", q.ordinal, q.usehull);
    match q.fn_id {
        12 => {
            let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
            let (flags, ignore) = (d.i32().unwrap(), d.i32().unwrap());
            let out = w.player_trace(s, e, flags, ignore).map(|t| pmtrace_bytes(&t, t.ent.map_or(-1, |e| e as i32)));
            let label = format!("PM_PlayerTrace usehull {}", q.usehull);
            r.note(&label, out.clone().map(|b| b == *res), || format!("{}: engine {} | ours {}", at(), describe_pmtrace(res), out.map(|b| describe_pmtrace(&b)).unwrap_or_default()));
        }
        3 => {
            let pos = vec3(&mut d).unwrap();
            let has = d.u8().unwrap() != 0;
            // The engine traces at pmove->origin: the call's state for synthetic calls; for live calls the
            // first position tested with a trace in this call (PM_CheckStuck passes pmove->origin first).
            if has && !c.synthetic && c.first_test_with_trace.is_none() {
                c.first_test_with_trace = Some(pos);
            }
            let origin = if c.synthetic { c.origin } else { c.first_test_with_trace.unwrap_or(pos) };
            let out = w.test_player_position(pos, origin);
            let label = format!("PM_TestPlayerPosition usehull {}", q.usehull);
            let ok = out.clone().map(|(hit, t)| {
                let mut b = hit.to_le_bytes().to_vec();
                if has {
                    b.extend(pmtrace_bytes(&t, t.ent.map_or(-1, |e| e as i32)));
                }
                b == *res
            });
            r.note(&label, ok, || format!("{}: engine hit {} | ours {:?}", at(), i32_at(res, 0), out.map(|o| o.0)));
        }
        9 => {
            let p = vec3(&mut d).unwrap();
            let wants = d.u8().unwrap() != 0;
            let out = w.point_contents(p);
            let ok = out.clone().map(|(cont, truec)| {
                let mut b = cont.to_le_bytes().to_vec();
                if wants {
                    b.extend(truec.to_le_bytes());
                }
                b == *res
            });
            r.note("PM_PointContents", ok, || format!("{}: engine {} | ours {:?}", at(), i32_at(res, 0), out));
        }
        18 => {
            let (list, index) = physref(&mut d).unwrap();
            c.hull_queries.insert(q.ordinal as i32, (list, index, q.usehull));
            let label = "PM_HullForBsp";
            let Some(pe) = c.lists.get(list as usize).and_then(|l| l.get(index as usize)) else {
                r.note(label, Err(Error::Malformed("physref outside the lists")), at);
                return;
            };
            let out = w.hull_for_bsp(pe).map(|(h, clip_mins, offset)| {
                let model = match pe.model {
                    Some(ModelRef::Brush(m)) => map.model(m).ok().map(|m| m.hulls[[1, 3, 0, 2][(q.usehull & 3) as usize]].clip_maxs),
                    _ => Some([0.0; 3]),
                };
                let mut b = Vec::new();
                b.extend(h.firstclipnode.to_le_bytes());
                b.extend(h.lastclipnode.to_le_bytes());
                for x in clip_mins.iter().chain(&model.unwrap_or_default()) {
                    b.extend(x.to_le_bytes());
                }
                b.push(1);
                for x in offset {
                    b.extend(x.to_le_bytes());
                }
                b
            });
            // Recorded: u32 pointer, i32 handle, u8 present, hull bytes 8..40, then opt vec3 offset.
            let rec = if res.len() >= 9 && res[8] == 1 { [&res[9..41], &res[41..]].concat() } else { Vec::new() };
            r.note(label, out.map(|b| b == rec), at);
        }
        11 => {
            let _ptr = d.u32();
            let handle = d.i32().unwrap();
            let _present = d.u8();
            let _hull = d.take(32);
            let num = d.i32().unwrap();
            let p = vec3(&mut d).unwrap();
            let Some(&(list, index, usehull)) = c.hull_queries.get(&handle) else {
                r.note("PM_HullPointContents", Err(Error::Unsupported("hull not from a PM_HullForBsp in this call")), at);
                return;
            };
            let pe = &c.lists[list as usize][index as usize];
            let w = PmWorld { usehull, ..w };
            let out = w.hull_for_bsp(pe).and_then(|(h, _, _)| h.point_contents(num, p));
            r.note("PM_HullPointContents", out.clone().map(|v| v == i32_at(res, 0)), || format!("{}: engine {} | ours {:?}", at(), i32_at(res, 0), out));
        }
        19 => {
            let (list, index) = physref(&mut d).unwrap();
            let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
            let has = d.u8().unwrap() != 0;
            if list != 0 {
                // trace_model takes a physents index; other lists are answered through a copy.
                let ents = &c.lists[list as usize];
                let w2 = PmWorld { ents, ..w };
                trace_model_note(&w2, index as usize, s, e, has, res, &at, r);
            } else {
                trace_model_note(&w, index as usize, s, e, has, res, &at, r);
            }
        }
        25 => {
            let ground = d.i32().unwrap();
            let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
            let out = w.trace_texture(ground, s, e).map(|o| o.and_then(|sid| map.surface_texture(sid)).map(<[u8]>::to_vec));
            let rec = Dec(res).str().unwrap().map(<[u8]>::to_vec);
            r.note("PM_TraceTexture", out.map(|o| o == rec), at);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn trace_model_note(w: &PmWorld, index: usize, s: [f32; 3], e: [f32; 3], has: bool, res: &[u8], at: &dyn Fn() -> String, r: &mut Report) {
    let out = w.trace_model(index, s, e);
    let ok = out.clone().map(|t| {
        let mut b = t.fraction.to_le_bytes().to_vec();
        if has {
            let mut tt = trace_t_fields(&t);
            // trace_t: ent (pointer, null here) at 48, hitgroup at 52.
            tt.splice(48..48, 0u32.to_le_bytes());
            b.extend(tt);
        }
        b == res
    });
    r.note("PM_TraceModel", ok, || format!("{}: fraction engine {:?} ours {:?}", at(), f32_at(res, 0), out.map(|t| t.fraction)));
}


// ---------------------------------------------------------------------------------------------------------
// Game-library queries

/// entvars_t (i386, 676 bytes) offsets (`crates/csrs-abi/src/layout.rs`).
mod ev {
    pub const ORIGIN: usize = 8;
    pub const ANGLES: usize = 80;
    pub const MODELINDEX: usize = 180;
    pub const ABSMIN: usize = 196;
    pub const ABSMAX: usize = 208;
    pub const MINS: usize = 220;
    pub const MAXS: usize = 232;
    pub const SIZE: usize = 244;
    pub const MOVETYPE: usize = 264;
    pub const SOLID: usize = 268;
    pub const SKIN: usize = 272;
    pub const RENDERMODE: usize = 328;
    pub const OWNER: usize = 408;
    pub const FLAGS: usize = 420;
    pub const CONTAINING: usize = 520;
    pub const GROUPINFO: usize = 576;
    pub const SEQUENCE: usize = 296;
    pub const FRAME: usize = 304;
    pub const CONTROLLER: usize = 316;
    pub const BLENDING: usize = 320;
    pub const GAMESTATE: usize = 568;
}

/// Reads `rel` under `dir`, matching each path component without regard to case, as the engine's file
/// system does (a map may name `models/PG-150.mdl` for `models/pg-150.mdl`).
fn read_nocase(dir: &std::path::Path, rel: &str) -> Option<Vec<u8>> {
    let mut at = dir.to_path_buf();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        let exact = at.join(part);
        at = if exact.exists() {
            exact
        } else {
            std::fs::read_dir(&at).ok()?.filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(part)))?
        };
    }
    std::fs::read(at).ok()
}

/// The studio models met so far, by name, parsed from the game data (`--game`).
#[derive(Default)]
struct StudioTable {
    by_name: BTreeMap<Vec<u8>, u32>,
    models: Vec<StudioModel>,
}

impl StudioTable {
    fn get(&mut self, game: Option<&PathBuf>, name: &[u8]) -> StudioRef {
        if let Some(&id) = self.by_name.get(name) {
            return StudioRef { id, flags: self.models[id as usize].flags };
        }
        let rel = String::from_utf8_lossy(name).into_owned();
        let bytes = game.and_then(|g| ["cstrike", "valve"].iter().find_map(|d| read_nocase(&g.join(d), &rel))).unwrap_or_else(|| panic!("studio model {rel} not found in --game"));
        let m = StudioModel::parse(&bytes).unwrap_or_else(|e| panic!("studio model {rel}: {e}"));
        let id = self.models.len() as u32;
        self.by_name.insert(name.to_vec(), id);
        self.models.push(m);
        StudioRef { id, flags: self.models[id as usize].flags }
    }
}

/// The key of one bone setup: model name and every argument, floats by bits.
#[allow(clippy::too_many_arguments)]
fn bones_key(model: &[u8], frame: f32, sequence: i32, angles: [f32; 3], origin: [f32; 3], controller: [u8; 4], blending: [u8; 2], ibone: i32, edict: i32) -> Vec<u32> {
    let mut k: Vec<u32> = model.iter().map(|&b| u32::from(b)).collect();
    k.push(u32::MAX);
    k.extend(bits(&[frame]));
    k.push(sequence as u32);
    k.extend(bits(&angles));
    k.extend(bits(&origin));
    k.extend(controller.iter().chain(&blending).map(|&b| u32::from(b)));
    k.push(ibone as u32);
    k.push(edict as u32);
    k
}

/// Bones as the game computed them in the recorded session, looked up by the request's full key (no frame runs
/// during the queries, so the game's private state is constant). `log` keeps our requests in order, to compare
/// with the engine's.
struct Recorded {
    by_key: BTreeMap<Vec<u32>, Vec<BoneMatrix>>,
    names: Vec<Vec<u8>>,
    log: BoneLog,
}

/// Our bone setups, as keys, in the order we asked them.
type BoneLog = Rc<RefCell<Vec<Vec<u32>>>>;

impl Bones for Recorded {
    fn setup_bones(&self, q: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
        let name = self.names.get(q.model.id as usize).ok_or(Error::Malformed("unknown studio id"))?;
        let key = bones_key(name, q.frame, q.sequence, q.angles, q.origin, q.controller, q.blending, q.ibone, q.edict.map_or(-1, |e| e as i32));
        self.log.borrow_mut().push(key.clone());
        self.by_key.get(&key).cloned().ok_or(Error::Unsupported("bones not recorded in the session (engine cache warm before it, or a different request)"))
    }
}

fn rec_key(b: &wqr::BonesRec) -> Vec<u32> {
    bones_key(&b.model, b.frame, b.sequence, b.angles, b.origin, b.controller, b.blending, b.ibone, b.edict)
}

fn rec_bones(b: &wqr::BonesRec) -> Vec<BoneMatrix> {
    b.bones.chunks_exact(12).map(|m| [[m[0], m[1], m[2], m[3]], [m[4], m[5], m[6], m[7]], [m[8], m[9], m[10], m[11]]]).collect()
}

/// The bone-setup order check. The engine's cache is not empty when a session starts (it is cleared only at a map
/// change, and not exported), so we may ask for bones the engine had cached: its calls must be ours in order, and
/// each extra call of ours a key the engine has not asked for earlier in the session.
fn bone_order(engine: &[Vec<u32>], ours: &[Vec<u32>]) -> (bool, usize, String) {
    let show = |k: &Vec<u32>| {
        let n = k.iter().position(|&x| x == u32::MAX).unwrap_or(0);
        format!("{} edict {} seq {}", k[..n].iter().map(|&b| b as u8 as char).collect::<String>(), k[k.len() - 1] as i32, k[n + 2] as i32)
    };
    let (mut j, mut extra) = (0, 0);
    for (i, k) in ours.iter().enumerate() {
        if engine.get(j) == Some(k) {
            j += 1;
        } else if engine[..j].contains(k) {
            return (false, extra, format!("our call {i} ({}) was asked by the engine earlier in the session, so it was cached", show(k)));
        } else {
            extra += 1;
        }
    }
    if j < engine.len() {
        return (false, extra, format!("engine call {j} ({}) is not among ours in order", show(&engine[j])));
    }
    (true, extra, String::new())
}

/// Every STUDIO_BONES record of a movement stream, in order.
fn pm_bones(bytes: &[u8]) -> Vec<wqr::BonesRec> {
    pmq::chunks(bytes).filter(|(k, _)| *k == wqr::kind::STUDIO_BONES).map(|(_, p)| wqr::BonesRec::decode(p).expect("bad STUDIO_BONES chunk")).collect()
}

fn sv_model(name: Option<&[u8]>, modelindex: i32, map_name: &str, game: Option<&PathBuf>, table: &mut StudioTable) -> Option<ModelRef> {
    if modelindex == 0 {
        return None;
    }
    let name = name.unwrap_or(&[]);
    if let Some(m) = model_ref(name, 0, map_name) {
        return Some(m);
    }
    if name.ends_with(b".mdl") {
        return Some(ModelRef::Studio(table.get(game, name)));
    }
    Some(ModelRef::Other)
}

/// `TraceResult` (56 bytes) as the engine would write it, `pHit` as an edict index (-1 for null).
fn trace_result_bytes(t: &Trace) -> Vec<u8> {
    let mut o = Vec::with_capacity(56);
    for b in [t.allsolid, t.startsolid, t.inopen, t.inwater] {
        o.extend_from_slice(&i32::from(b).to_le_bytes());
    }
    o.extend_from_slice(&t.fraction.to_le_bytes());
    for x in t.endpos {
        o.extend_from_slice(&x.to_le_bytes());
    }
    o.extend_from_slice(&t.plane.dist.to_le_bytes());
    for x in t.plane.normal {
        o.extend_from_slice(&x.to_le_bytes());
    }
    o.extend_from_slice(&t.ent.map_or(-1, |e| e as i32).to_le_bytes());
    o.extend_from_slice(&t.hitgroup.to_le_bytes());
    o
}

fn describe_trace_result(b: &[u8]) -> String {
    format!(
        "allsolid {} startsolid {} inopen {} inwater {} fraction {:?} endpos {:?} dist {:?} normal {:?} hit {} hitgroup {}",
        i32_at(b, 0),
        i32_at(b, 4),
        i32_at(b, 8),
        i32_at(b, 12),
        f32_at(b, 16),
        v3_at(b, 20),
        f32_at(b, 32),
        v3_at(b, 36),
        i32_at(b, 48),
        i32_at(b, 52)
    )
}

/// Counts the edge cases an equal `TraceResult` exercised. `rotated` lists brush entities with angles.
fn cover(r: &mut Report, start: [f32; 3], end: [f32; 3], res: &[u8], rotated: &std::collections::BTreeSet<i32>, studio: &std::collections::BTreeSet<i32>) {
    let mut add = |k: &'static str| *r.coverage.entry(k).or_default() += 1;
    add("traces");
    if start == end {
        add("zero-length move");
    }
    if i32_at(res, 0) != 0 {
        add("allsolid");
    }
    if i32_at(res, 4) != 0 {
        add("startsolid");
    }
    if i32_at(res, 4) != 0 && i32_at(res, 0) == 0 {
        add("startsolid, then out");
    }
    let f = f32_at(res, 16);
    if f > 0.0 && f < 1.0 {
        add("0 < fraction < 1");
    }
    match i32_at(res, 48) {
        0 => add("hit: world"),
        -1 => {}
        e if rotated.contains(&e) => add("hit: rotated brush entity"),
        e if studio.contains(&e) => {
            add("hit: studio entity");
            if i32_at(res, 52) != 0 {
                add("hit: studio entity, hitgroup set");
            }
        }
        _ => add("hit: other entity"),
    }
    let n = v3_at(res, 36);
    if f < 1.0 && n.iter().filter(|x| **x != 0.0).count() > 1 {
        add("non-axial plane hit");
    }
}

/// The deepest path in each hull of each brush model, in nodes (what a walker's depth limit must allow), and
/// whether every hull and every model's node tree is a tree: no node reached twice from its head, which is
/// what lets the walkers bound a query's work by one visit per node.
fn deepest(map: &Map) -> (usize, String, usize) {
    let mut best = (0, String::new(), 0);
    let mut shared = 0;
    // The unfolded size of each graph: every path from the head, i.e. the most nodes any walk can enter.
    let mut unfold_max = (0u64, String::new());
    for m in 0..map.bsp.models.len() {
        for h in 0..4 {
            let Ok(hull) = map.hull(m, h) else { continue };
            let mut un = 0u64;
            let mut st = vec![hull.firstclipnode];
            while let Some(n) = st.pop() {
                let Some(c) = usize::try_from(n).ok().and_then(|i| hull.clipnodes.get(i)) else { continue };
                un += 1;
                if un > 1 << 26 {
                    break;
                }
                st.extend(c.children.iter().map(|&k| i32::from(k)));
            }
            if un > unfold_max.0 {
                unfold_max = (un, format!("model {m} hull {h}, {} clip nodes in the lump", hull.clipnodes.len()));
            }
            let mut seen = vec![false; hull.clipnodes.len()];
            let mut stack = vec![(hull.firstclipnode, 1usize)];
            let mut steps = 0;
            while let Some((n, d)) = stack.pop() {
                steps += 1;
                if n < 0 || steps > 1 << 22 {
                    continue;
                }
                let Some(c) = hull.clipnodes.get(n as usize) else { continue };
                if std::mem::replace(&mut seen[n as usize], true) {
                    shared += 1;
                    continue;
                }
                if d > best.0 {
                    best = (d, format!("model {m} hull {h}"), 0);
                }
                for k in c.children {
                    stack.push((i32::from(k), d + 1));
                }
            }
        }
        // The node tree the surface walk uses.
        let b = &map.bsp;
        let head = usize::try_from(b.models[m].hulls[0].firstclipnode).unwrap_or(usize::MAX);
        let mut un = 0u64;
        let mut st = vec![head];
        while let Some(n) = st.pop() {
            let Some(node) = b.nodes.get(n) else { continue };
            un += 1;
            if un > 1 << 26 {
                break;
            }
            st.extend(node.children.iter().filter_map(|c| if let csrs_bsp::Child::Node(id) = c { Some(id.index()) } else { None }));
        }
        if un > unfold_max.0 {
            unfold_max = (un, format!("model {m} node tree, {} nodes", b.nodes.len()));
        }
        let mut seen = vec![false; b.nodes.len()];
        let mut stack = vec![head];
        while let Some(n) = stack.pop() {
            let Some(node) = b.nodes.get(n) else { continue };
            if std::mem::replace(&mut seen[n], true) {
                shared += 1;
                continue;
            }
            for c in node.children {
                if let csrs_bsp::Child::Node(id) = c {
                    stack.push(id.index());
                }
            }
        }
    }
    best.2 = shared;
    println!("largest unfolded graph: {} node entries ({})", unfold_max.0, unfold_max.1);
    best
}

static SHOW: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The server stream; returns the world (its studio state) for the session's movement stream, and the engine's
/// bone setups in order.
fn sv_stream(map: &Map, map_name: &str, game: Option<&PathBuf>, bytes: &[u8], tag: &str, r: &mut Report, pm_extra: &[wqr::BonesRec]) -> (W, Vec<Vec<u32>>, BoneLog) {
    let c = wqr::read(bytes).unwrap_or_else(|e| panic!("{tag}: {e}"));
    let mut w = W { sv: SvWorld::new(map.clone()), ents: Bodies::default() };
    let mut cache = StudioTable::default();
    // Pointers in the snapshot are identities: each edict's own address is its pContainingEntity.
    let by_ptr: BTreeMap<u32, i32> = c.edicts.iter().map(|e| (u32_at(&e.entvars, ev::CONTAINING), e.index)).collect();
    for e in &c.edicts {
        let v = &e.entvars;
        let owner = match u32_at(v, ev::OWNER) {
            0 => None,
            p => Some(*by_ptr.get(&p).unwrap_or_else(|| panic!("{tag}: owner of edict {} is not in the snapshot", e.index)) as u32),
        };
        let body = Body {
            origin: v3_at(v, ev::ORIGIN),
            angles: v3_at(v, ev::ANGLES),
            mins: v3_at(v, ev::MINS),
            maxs: v3_at(v, ev::MAXS),
            absmin: v3_at(v, ev::ABSMIN),
            absmax: v3_at(v, ev::ABSMAX),
            size: v3_at(v, ev::SIZE),
            solid: i32_at(v, ev::SOLID),
            movetype: i32_at(v, ev::MOVETYPE),
            skin: i32_at(v, ev::SKIN),
            flags: i32_at(v, ev::FLAGS),
            rendermode: i32_at(v, ev::RENDERMODE),
            groupinfo: i32_at(v, ev::GROUPINFO),
            owner,
            model: sv_model(e.model.as_deref(), i32_at(v, ev::MODELINDEX), map_name, game, &mut cache),
            frame: f32_at(v, ev::FRAME),
            sequence: i32_at(v, ev::SEQUENCE),
            controller: [v[ev::CONTROLLER], v[ev::CONTROLLER + 1], v[ev::CONTROLLER + 2], v[ev::CONTROLLER + 3]],
            blending: [v[ev::BLENDING], v[ev::BLENDING + 1]],
            gamestate: i32_at(v, ev::GAMESTATE),
        };
        w.ents.set(e.index as u32, Some(body));
    }
    // Studio models and the recorded bones (this stream's and the session's movement stream's).
    let names: Vec<Vec<u8>> = {
        let mut v = vec![Vec::new(); cache.models.len()];
        for (n, &id) in &cache.by_name {
            v[id as usize] = n.clone();
        }
        v
    };
    let engine_order: Vec<Vec<u32>> = c.bones.values().flatten().chain(pm_extra).map(rec_key).collect();
    let mut by_key = BTreeMap::new();
    for b in c.bones.values().flatten().chain(pm_extra) {
        by_key.insert(rec_key(b), rec_bones(b));
    }
    let log = Rc::new(RefCell::new(Vec::new()));
    w.sv.studio = Studio { models: std::mem::take(&mut cache.models), ..Studio::default() };
    w.ents.bones = Box::new(Recorded { by_key, names, log: log.clone() });
    let rotated: std::collections::BTreeSet<i32> = c
        .edicts
        .iter()
        .filter(|e| w.body(e.index as u32).is_some_and(|b| matches!(b.model, Some(ModelRef::Brush(m)) if m > 0) && b.angles != [0.0; 3]))
        .map(|e| e.index)
        .collect();
    *r.coverage.entry("brush entities with angles in the snapshot").or_default() += rotated.len() as u64;
    for e in &c.edicts {
        if let Some(b) = w.body(e.index as u32).filter(|b| matches!(b.model, Some(ModelRef::Studio(_)))) {
            let k = if b.flags & (csrs_world::consts::flags::CLIENT | csrs_world::consts::flags::FAKECLIENT) != 0 { "client" } else { "other" };
            *r.coverage.entry(if b.gamestate == 1 { format!("studio entities in the snapshot: {k}, gamestate 1 (last hitbox dropped)") } else { format!("studio entities in the snapshot: {k}, gamestate {}", b.gamestate) }.leak()).or_default() += 1;
        }
    }
    let studio_ents: std::collections::BTreeSet<i32> = c.edicts.iter().filter(|e| w.body(e.index as u32).is_some_and(|b| matches!(b.model, Some(ModelRef::Studio(_))))).map(|e| e.index).collect();
    // Link order. A stream with AREA_LINKS holds the engine's lists: link in that order, then offer every other
    // edict to `link` (none may land in a list), and compare the whole tree. Older streams: edict order, an
    // approximation that can change which of two tied entities a trace reports.
    match c.areas.first() {
        Some(rec) => {
            let mut bad = Vec::new();
            for n in rec {
                for l in &n.lists {
                    for &e in l {
                        w.link(e as u32);
                    }
                }
            }
            let recorded: std::collections::BTreeSet<i32> = rec.iter().flat_map(|n| n.lists.iter().flatten().copied()).collect();
            for e in &c.edicts {
                if !recorded.contains(&e.index) {
                    w.link(e.index as u32);
                }
            }
            let ours = &w.area.nodes;
            for (i, n) in rec.iter().enumerate().take(ours.len()) {
                let o = &ours[i];
                let children = if o.axis == -1 { [-1, -1] } else { [o.children[0] as i32, o.children[1] as i32] };
                if (o.axis, o.dist.to_bits(), children) != (n.axis, n.dist.to_bits(), n.children) {
                    bad.push(format!("node {i}: engine axis {} dist {:?} children {:?} | ours axis {} dist {:?} children {children:?}", n.axis, n.dist, n.children, o.axis, o.dist));
                }
                for k in 0..3 {
                    let ol: Vec<i32> = o.lists[k].iter().map(|&x| x as i32).collect();
                    if ol != n.lists[k] {
                        bad.push(format!("node {i} list {k}: engine {:?} | ours {ol:?}", n.lists[k]));
                    }
                }
            }
            let label = "area tree (nodes and link lists)";
            r.note(label, Ok(bad.is_empty() && rec.len() >= ours.len()), || format!("{tag}: {}", bad.join("; ")));
            if let Some(n) = SHOW.get().filter(|_| !bad.is_empty()) {
                eprintln!("{n}: {bad:?}");
            }
            r.note("area links unchanged by the queries", Ok(c.areas.len() == 2 && c.areas[0] == c.areas[1]), || tag.to_string());
        }
        None => {
            for e in &c.edicts {
                w.link(e.index as u32);
            }
        }
    }
    // --show <edict>,<edict>...: what the snapshot says of these edicts, and where they hang.
    if let Some(list) = SHOW.get() {
        for n in list.split(',').filter_map(|x| x.parse::<u32>().ok()) {
            let rec = c.edicts.iter().find(|e| e.index == n as i32);
            let cls = rec.and_then(|e| e.classname.clone()).map(|v| String::from_utf8_lossy(&v).into_owned());
            eprintln!("edict {n} {cls:?} serial {:?} {:?} area {:?}", rec.map(|e| e.serial), w.body(n), w.area.link_of(n));
        }
    }
    for q in &c.queries {
        let mut d = Dec(&q.args);
        let res = &q.result;
        let at = || format!("{tag} ordinal {}", q.ordinal);
        let skip = |v: i32| u32::try_from(v).ok();
        match q.kind {
            SvKind::TraceLine => {
                let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
                let (nm, sk) = (d.i32().unwrap(), d.i32().unwrap());
                let out = w.sv.trace_line(&w.ents, s, e, nm, skip(sk), 0).map(|t| trace_result_bytes(&t));
                if out.as_ref().is_ok_and(|b| b == res) {
                    cover(r, s, e, res, &rotated, &studio_ents);
                }
                let label = format!("pfnTraceLine no_monsters {nm}");
                r.note(&label, out.clone().map(|b| b == *res), || format!("{}: engine {} | ours {}", at(), describe_trace_result(res), out.map(|b| describe_trace_result(&b)).unwrap_or_default()));
            }
            SvKind::TraceHull => {
                let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
                let (nm, hull, sk) = (d.i32().unwrap(), d.i32().unwrap(), d.i32().unwrap());
                let out = w.sv.trace_hull(&w.ents, s, e, nm, hull, skip(sk), 0).map(|t| trace_result_bytes(&t));
                if out.as_ref().is_ok_and(|b| b == res) {
                    cover(r, s, e, res, &rotated, &studio_ents);
                }
                let label = format!("pfnTraceHull hull {hull}");
                r.note(&label, out.clone().map(|b| b == *res), || format!("{}: engine {} | ours {}", at(), describe_trace_result(res), out.map(|b| describe_trace_result(&b)).unwrap_or_default()));
            }
            SvKind::PointContents => {
                let p = vec3(&mut d).unwrap();
                let out = w.sv.point_contents(&w.ents, p).map(|(c, _)| c);
                r.note("pfnPointContents", out.clone().map(|c| c == i32_at(res, 0)), || format!("{}: engine {} | ours {:?}", at(), i32_at(res, 0), out));
            }
            SvKind::TraceModel => {
                let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
                let (hull, ent) = (d.i32().unwrap(), d.i32().unwrap());
                let out = w.sv.trace_model(&w.ents, s, e, hull, ent as u32, 0).map(|t| t.map(|t| trace_result_bytes(&t)));
                if out.as_ref().is_ok_and(|b| b.as_deref() == Some(&res[..])) {
                    cover(r, s, e, res, &rotated, &studio_ents);
                }
                let label = format!("pfnTraceModel hull {hull}");
                r.note(&label, out.clone().map(|b| b.as_deref() == Some(&res[..])), || format!("{}: engine {} | ours {}", at(), describe_trace_result(res), out.ok().flatten().map(|b| describe_trace_result(&b)).unwrap_or_default()));
            }
            SvKind::TraceTexture => {
                let ent = d.i32().unwrap();
                let (s, e) = (vec3(&mut d).unwrap(), vec3(&mut d).unwrap());
                let out = match u32::try_from(ent) {
                    Ok(ent) => w.sv.trace_texture(&w.ents, ent, s, e).map(|o| o.and_then(|sid| map.surface_texture(sid)).map(<[u8]>::to_vec)),
                    Err(_) => Ok(None),
                };
                let rec = Dec(res).str().unwrap().map(<[u8]>::to_vec);
                r.note("pfnTraceTexture", out.map(|o| o == rec), at);
            }
        }
    }
    (w, engine_order, log)
}

// ---------------------------------------------------------------------------------------------------------

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut bsp, mut pms, mut svs, mut out, mut max_examples, mut game) = (None, Vec::new(), Vec::new(), None, 20usize, None);
    let mut sessions: Vec<PathBuf> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bsp" => bsp = args.next().map(PathBuf::from),
            "--pm" => pms.push(PathBuf::from(args.next().expect("--pm <file>"))),
            "--sv" => svs.push(PathBuf::from(args.next().expect("--sv <file>"))),
            "--session" => sessions.push(PathBuf::from(args.next().expect("--session <dir>"))),
            "--out" => out = args.next().map(PathBuf::from),
            "--game" => game = args.next().map(PathBuf::from),
            "--show" => {
                let _ = SHOW.set(args.next().unwrap_or_default());
            }
            "--examples" => max_examples = args.next().and_then(|v| v.parse().ok()).expect("--examples <n>"),
            _ => panic!("unknown argument {a}"),
        }
    }
    let bsp = bsp.expect("--bsp <map.bsp>");
    let map_name = bsp.file_stem().unwrap().to_string_lossy().into_owned();
    let bytes = std::fs::read(&bsp).expect("read the map");
    let loaded = csrs_bsp::load(&bytes, &LoadOptions { world: true, hulls: CS_HULLS, entities: None }).expect("csrs-bsp load");
    let map = Map::new(loaded);
    let (depth, at, shared) = deepest(&map);
    println!("deepest clip path: {depth} nodes ({at}); the walkers allow {}; nodes reached twice from a head (clip and node trees): {shared}", csrs_world::hull::MAX_DEPTH);
    let mut r = Report { max_examples, ..Report::default() };
    for p in &pms {
        let b = std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let tag = p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() + "/" + &p.file_name().unwrap().to_string_lossy();
        pm_stream(&map, &map_name, &b, &tag, &mut r, None);
    }
    for p in &svs {
        let b = std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let tag = p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() + "/" + &p.file_name().unwrap().to_string_lossy();
        sv_stream(&map, &map_name, game.as_ref(), &b, &tag, &mut r, &[]);
    }
    // A session: its server stream, then its movement stream with the same studio state and bones, in the order
    // the engine asked them (ffi_wqrandom.rs).
    for d in &sessions {
        let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let sv = std::fs::read(d.join("sv-random.bin")).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        let pm = std::fs::read(d.join("pmove-random.bin")).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        let extra = pm_bones(&pm);
        let (w, engine_order, log) = sv_stream(&map, &map_name, game.as_ref(), &sv, &format!("{name}/sv-random.bin"), &mut r, &extra);
        pm_stream(&map, &map_name, &pm, &format!("{name}/pmove-random.bin"), &mut r, Some(&w));
        let ours = log.borrow().clone();
        *r.coverage.entry("studio bone setups recorded by the engine").or_default() += engine_order.len() as u64;
        *r.coverage.entry("studio bone setups asked by csrs-world").or_default() += ours.len() as u64;
        let (ok, extra, why) = bone_order(&engine_order, &ours);
        *r.coverage.entry("studio bone setups asked only by csrs-world (engine cache warm before the session)").or_default() += extra as u64;
        r.note("studio bone setups: the engine's calls, in order", Ok(ok), || format!("{name}: {why}"));
    }
    let mut s = String::new();
    writeln!(s, "# world_parity: `{map_name}`\n").unwrap();
    writeln!(s, "| query | compared | equal | different | deferred | refused |\n|---|---:|---:|---:|---:|---:|").unwrap();
    let mut total = Count::default();
    for (k, c) in &r.counts {
        writeln!(s, "| `{k}` | {} | {} | {} | {} | {} |", c.compared, c.equal, c.different, c.deferred, c.refused).unwrap();
        total.compared += c.compared;
        total.equal += c.equal;
        total.different += c.different;
        total.deferred += c.deferred;
        total.refused += c.refused;
    }
    writeln!(s, "| **total** | {} | {} | {} | {} | {} |", total.compared, total.equal, total.different, total.deferred, total.refused).unwrap();
    if !r.deferred_why.is_empty() {
        writeln!(s, "\nDeferred:\n").unwrap();
        for (k, v) in &r.deferred_why {
            writeln!(s, "- {k}: {v}").unwrap();
        }
    }
    if !r.coverage.is_empty() {
        writeln!(s, "\nCovered among the equal server traces (`TraceResult` answers):\n").unwrap();
        for (k, v) in &r.coverage {
            writeln!(s, "- {k}: {v}").unwrap();
        }
    }
    if !r.examples.is_empty() {
        writeln!(s, "\nFirst differences:\n").unwrap();
        for e in &r.examples {
            writeln!(s, "- {e}").unwrap();
        }
    }
    print!("{s}");
    if let Some(o) = out {
        std::fs::write(o, &s).expect("write the report");
    }
    let _ = bits;
    std::process::exit(i32::from(r.bad() > 0));
}
