// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement recording format **v2** (`pmove-v2.bin`, magic `CSRSPM02`): every `PM_Init` and `PM_Move`
//! call with its inputs, outputs, and every world query, side effect and nondeterministic input the
//! movement code obtained through the `playermove_t` callbacks, in execution order.
//!
//! Format v1 (`pmove.bin`, `record.rs`) is unchanged and still written; v2 is a separate stream.
//! The full description, with field layouts, is `docs/pmove-format.md`. This module is the reference
//! encoder and decoder; it has no target-specific code.
//!
//! Stream: `CSRSPM02` then chunks. Chunk = `u16 kind`, `u32 length`, `length` payload bytes
//! (all little-endian). Unknown kinds can be skipped by length, so the format can grow.
use std::collections::BTreeMap;

pub const MAGIC: &[u8; 8] = b"CSRSPM02";

/// Chunk kinds.
pub mod kind {
    /// Text `key=value` lines: format version, measured layout sizes, environment facts.
    pub const STREAM_INFO: u16 = 0x01;
    /// u32 seq, u8 entry (0 = PM_Init, 1 = PM_Move, 2 = synthetic query batch, wq-random mode), i32 server
    /// argument (-1 for PM_Init and synthetic calls),
    /// f32 server time, i32 player_index.
    pub const CALL_BEGIN: u16 = 0x10;
    /// head[592] cmd[52] i32 nummoveent i32 numvisent physinfo[256] movevars[160] hulls[96] i32 runfuncs.
    pub const STATE_BEFORE: u16 = 0x11;
    /// u8 list (0 = physents, 1 = moveents, 2 = visents), u32 count, then per entity: raw physent_t[224],
    /// str model name (empty when the model pointer is null), i32 model type (-1 when null).
    pub const ENTITIES: u16 = 0x12;
    /// Game-library state read directly (when the symbol is exported): str name, u32 len, bytes.
    pub const GAME_STATE: u16 = 0x13;
    /// One callback invocation; see [`Query`].
    pub const QUERY: u16 = 0x20;
    /// head[592] i32 numtouch, touchindex[numtouch] (pmtrace_t, 68 B each).
    pub const STATE_AFTER: u16 = 0x30;
    /// u32 seq, u32 number of QUERY chunks in the call.
    pub const CALL_END: u16 = 0x3F;
    /// Client command seen by the game (outside any call): i32 entity index, f32 time, str command line.
    pub const CLIENT_COMMAND: u16 = 0x40;
    /// Format 2 addition (S0.5 coverage sessions): f32 server time, str label. A segment label written by the
    /// movement-coverage director; readers that do not know it skip it like any unknown chunk.
    pub const MARK: u16 = 0x41;
}

/// What a callback is, for replay: a world query is validated and answered from the record; a side
/// effect is validated only; a nondeterministic input is answered from the record; a game callback is
/// the engine calling back into game code during a query (the replay calls the code under test and
/// compares); a utility is a pure helper or resource access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Class {
    WorldQuery = 0,
    SideEffect = 1,
    Nondeterministic = 2,
    GameCallback = 3,
    Utility = 4,
}

/// Callback identifiers. 1-30 follow the order of the function pointers in `playermove_t`
/// (`pm_shared/pm_defs.h`); 31 is the filter callback of the `*Ex` functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u16)]
pub enum Fn {
    InfoValueForKey = 1,
    Particle = 2,
    TestPlayerPosition = 3,
    ConNPrintf = 4,
    ConDPrintf = 5,
    ConPrintf = 6,
    SysFloatTime = 7,
    StuckTouch = 8,
    PointContents = 9,
    TruePointContents = 10,
    HullPointContents = 11,
    PlayerTrace = 12,
    TraceLine = 13,
    RandomLong = 14,
    RandomFloat = 15,
    GetModelType = 16,
    GetModelBounds = 17,
    HullForBsp = 18,
    TraceModel = 19,
    ComFileSize = 20,
    ComLoadFile = 21,
    ComFreeFile = 22,
    Memfgets = 23,
    PlaySound = 24,
    TraceTexture = 25,
    PlaybackEventFull = 26,
    PlayerTraceEx = 27,
    TestPlayerPositionEx = 28,
    TraceLineEx = 29,
    TraceSurface = 30,
    Filter = 31,
}

/// (id, name, class, offset of the pointer in i386 `playermove_t`; 0 for the filter, which is not a field).
pub const FNS: [(Fn, &str, Class, usize); 31] = [
    (Fn::InfoValueForKey, "PM_Info_ValueForKey", Class::Utility, 324_948),
    (Fn::Particle, "PM_Particle", Class::SideEffect, 324_952),
    (Fn::TestPlayerPosition, "PM_TestPlayerPosition", Class::WorldQuery, 324_956),
    (Fn::ConNPrintf, "Con_NPrintf", Class::SideEffect, 324_960),
    (Fn::ConDPrintf, "Con_DPrintf", Class::SideEffect, 324_964),
    (Fn::ConPrintf, "Con_Printf", Class::SideEffect, 324_968),
    (Fn::SysFloatTime, "Sys_FloatTime", Class::Nondeterministic, 324_972),
    (Fn::StuckTouch, "PM_StuckTouch", Class::SideEffect, 324_976),
    (Fn::PointContents, "PM_PointContents", Class::WorldQuery, 324_980),
    (Fn::TruePointContents, "PM_TruePointContents", Class::WorldQuery, 324_984),
    (Fn::HullPointContents, "PM_HullPointContents", Class::WorldQuery, 324_988),
    (Fn::PlayerTrace, "PM_PlayerTrace", Class::WorldQuery, 324_992),
    (Fn::TraceLine, "PM_TraceLine", Class::WorldQuery, 324_996),
    (Fn::RandomLong, "RandomLong", Class::Nondeterministic, 325_000),
    (Fn::RandomFloat, "RandomFloat", Class::Nondeterministic, 325_004),
    (Fn::GetModelType, "PM_GetModelType", Class::WorldQuery, 325_008),
    (Fn::GetModelBounds, "PM_GetModelBounds", Class::WorldQuery, 325_012),
    (Fn::HullForBsp, "PM_HullForBsp", Class::WorldQuery, 325_016),
    (Fn::TraceModel, "PM_TraceModel", Class::WorldQuery, 325_020),
    (Fn::ComFileSize, "COM_FileSize", Class::Utility, 325_024),
    (Fn::ComLoadFile, "COM_LoadFile", Class::Utility, 325_028),
    (Fn::ComFreeFile, "COM_FreeFile", Class::Utility, 325_032),
    (Fn::Memfgets, "memfgets", Class::Utility, 325_036),
    (Fn::PlaySound, "PM_PlaySound", Class::SideEffect, 325_044),
    (Fn::TraceTexture, "PM_TraceTexture", Class::WorldQuery, 325_048),
    (Fn::PlaybackEventFull, "PM_PlaybackEventFull", Class::SideEffect, 325_052),
    (Fn::PlayerTraceEx, "PM_PlayerTraceEx", Class::WorldQuery, 325_056),
    (Fn::TestPlayerPositionEx, "PM_TestPlayerPositionEx", Class::WorldQuery, 325_060),
    (Fn::TraceLineEx, "PM_TraceLineEx", Class::WorldQuery, 325_064),
    (Fn::TraceSurface, "PM_TraceSurface", Class::WorldQuery, 325_068),
    (Fn::Filter, "pfnIgnore (game filter)", Class::GameCallback, 0),
];

pub fn fn_info(id: u16) -> Option<(Fn, &'static str, Class, usize)> {
    FNS.iter().copied().find(|f| f.0 as u16 == id)
}

/// i386 layouts the recorder depends on, measured by `layout/run.sh` (clang, engine headers).
pub mod layout {
    pub const PHYSENTS: usize = 592;
    pub const MOVEENTS: usize = 134_996;
    pub const VISENTS: usize = 149_336;
    pub const MAX_PHYSENTS: usize = 600;
    pub const MAX_MOVEENTS: usize = 64;
    pub const TOUCHINDEX: usize = 283_792;
    pub const MAX_TOUCH: usize = 600;
    pub const RUNFUNCS: usize = 325_040;
    pub const USEHULL: usize = 188;
    pub const PHYSENT_SIZE: usize = 224;
    pub const PHYSENT_MODEL: usize = 48;
    pub const PMTRACE_SIZE: usize = 68;
    pub const PMTRACE_ENT: usize = 48;
    pub const TRACE_T_SIZE: usize = 56;
    pub const MODEL_NAME: usize = 0;
    pub const MODEL_NAME_LEN: usize = 64;
    pub const MODEL_TYPE: usize = 68;
    pub const MODEL_HULLS: usize = 208;
    pub const MAX_MAP_HULLS: usize = 4;
    pub const HULL_SIZE: usize = 40;
    /// `firstclipnode` .. `clip_maxs` inside `hull_t` (the two pointers before are not recorded).
    pub const HULL_DATA: core::ops::Range<usize> = 8..40;
}

/// Little-endian writer for chunk payloads. Every value has a fixed encoding:
/// vec3 = 3 x f32; optional vec3 = u8 present + vec3; str = u16 length + bytes, 0xFFFF for a null pointer.
#[derive(Default, Debug, Clone)]
pub struct Enc(pub Vec<u8>);

impl Enc {
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn vec3(&mut self, v: [f32; 3]) -> &mut Self {
        v.iter().for_each(|x| {
            self.f32(*x);
        });
        self
    }
    pub fn opt_vec3(&mut self, v: Option<[f32; 3]>) -> &mut Self {
        match v {
            Some(v) => self.u8(1).vec3(v),
            None => self.u8(0),
        }
    }
    pub fn str(&mut self, s: Option<&[u8]>) -> &mut Self {
        match s {
            Some(b) => {
                let b = &b[..b.len().min(0xFFFE)];
                self.u16(b.len() as u16);
                self.0.extend_from_slice(b);
            }
            None => {
                self.u16(0xFFFF);
            }
        }
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.0.extend_from_slice(b);
        self
    }
}

/// Reference to an entity passed as a `physent_t *`: list (0 phys, 1 move, 2 vis) and index, or
/// list 0xFF with the raw pointer when it is not inside one of the lists.
pub fn enc_physref(e: &mut Enc, list_index: Option<(u8, u32)>, raw: u32) {
    match list_index {
        Some((l, i)) => e.u8(l).u32(i),
        None => e.u8(0xFF).u32(raw),
    };
}

/// Appends one chunk.
pub fn chunk(out: &mut Vec<u8>, kind: u16, payload: &[u8]) {
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
}

/// The payload of a QUERY chunk:
/// u32 ordinal (position in the call's execution order, assigned when the callback is entered),
/// u16 fn id, u8 depth (0 = called by the movement code, 1 = called by the engine during a depth-0
/// query), u8 class, i32 usehull at entry (implicit input of the player traces), then
/// u16 args length + args, u16 result length + result. Layouts per function: `docs/pmove-format.md`.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub ordinal: u32,
    pub fn_id: u16,
    pub depth: u8,
    pub class: u8,
    pub usehull: i32,
    pub args: Vec<u8>,
    pub result: Vec<u8>,
}

impl Query {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::default();
        e.u32(self.ordinal).u16(self.fn_id).u8(self.depth).u8(self.class).i32(self.usehull);
        e.u16(self.args.len() as u16).bytes(&self.args);
        e.u16(self.result.len() as u16).bytes(&self.result);
        e.0
    }

    pub fn decode(p: &[u8]) -> Option<Query> {
        let mut r = Dec(p);
        let ordinal = r.u32()?;
        let fn_id = r.u16()?;
        let depth = r.u8()?;
        let class = r.u8()?;
        let usehull = r.i32()?;
        let al = r.u16()? as usize;
        let args = r.take(al)?.to_vec();
        let rl = r.u16()? as usize;
        let result = r.take(rl)?.to_vec();
        Some(Query { ordinal, fn_id, depth, class, usehull, args, result })
    }
}

/// Little-endian reader.
pub struct Dec<'a>(pub &'a [u8]);

impl<'a> Dec<'a> {
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn str(&mut self) -> Option<Option<&'a [u8]>> {
        let n = self.u16()?;
        if n == 0xFFFF {
            return Some(None);
        }
        Some(Some(self.take(n as usize)?))
    }
}

/// Iterates over the chunks of a v2 stream (after the magic). Stops at a truncated chunk.
pub fn chunks(stream: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = stream.strip_prefix(MAGIC.as_slice()).unwrap_or(&[]);
    std::iter::from_fn(move || {
        if rest.len() < 6 {
            return None;
        }
        let k = u16::from_le_bytes([rest[0], rest[1]]);
        let n = u32::from_le_bytes([rest[2], rest[3], rest[4], rest[5]]) as usize;
        if rest.len() < 6 + n {
            return None;
        }
        let payload = &rest[6..6 + n];
        rest = &rest[6 + n..];
        Some((k, payload))
    })
}

/// Structural check of a v2 stream, the first thing a replay does: calls are bracketed, each call's
/// queries have ordinals 0..n with no gap or repeat, nested queries are game callbacks, and every
/// function id is known. Returns counts for reporting.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Summary {
    pub calls_init: u64,
    pub calls_move: u64,
    /// Entry 2: synthetic calls of wq-random mode (`pmove-random.bin`): no movement call, only queries
    /// the spy asked through the engine's callbacks.
    pub calls_synthetic: u64,
    pub queries: u64,
    pub per_fn: BTreeMap<u16, u64>,
    pub nested: u64,
    pub client_commands: u64,
    pub marks: Vec<(f32, String)>,
    pub max_queries_in_call: u64,
    pub entities: [u64; 3],
    pub game_state_chunks: u64,
    pub info: Vec<String>,
}

pub fn validate(stream: &[u8]) -> Result<Summary, String> {
    if !stream.starts_with(MAGIC) {
        return Err("missing CSRSPM02 magic".into());
    }
    let mut s = Summary::default();
    let mut open: Option<(u32, Vec<u32>)> = None;
    let mut next_seq = 0u32;
    for (k, p) in chunks(stream) {
        let mut d = Dec(p);
        match k {
            kind::STREAM_INFO => s.info.extend(String::from_utf8_lossy(p).lines().map(String::from)),
            kind::CALL_BEGIN => {
                if open.is_some() {
                    return Err("CALL_BEGIN inside a call".into());
                }
                let seq = d.u32().ok_or("short CALL_BEGIN")?;
                if seq != next_seq {
                    return Err(format!("call seq {seq}, expected {next_seq}"));
                }
                next_seq += 1;
                match d.u8() {
                    Some(0) => s.calls_init += 1,
                    Some(1) => s.calls_move += 1,
                    Some(2) => s.calls_synthetic += 1,
                    e => return Err(format!("bad entry {e:?}")),
                }
                open = Some((seq, Vec::new()));
            }
            kind::QUERY => {
                let q = Query::decode(p).ok_or("short QUERY")?;
                let (_, ords) = open.as_mut().ok_or("QUERY outside a call")?;
                let (_, _, class, _) = fn_info(q.fn_id).ok_or(format!("unknown fn id {}", q.fn_id))?;
                if q.depth > 0 {
                    s.nested += 1;
                    if class != Class::GameCallback {
                        return Err(format!("nested query fn {} is not a game callback", q.fn_id));
                    }
                }
                ords.push(q.ordinal);
                s.queries += 1;
                *s.per_fn.entry(q.fn_id).or_insert(0) += 1;
            }
            kind::ENTITIES => {
                let list = d.u8().ok_or("short ENTITIES")? as usize;
                let n = d.u32().ok_or("short ENTITIES")?;
                *s.entities.get_mut(list).ok_or("bad entity list")? += u64::from(n);
            }
            kind::GAME_STATE => s.game_state_chunks += 1,
            kind::CALL_END => {
                let (seq, mut ords) = open.take().ok_or("CALL_END outside a call")?;
                let end_seq = d.u32().ok_or("short CALL_END")?;
                let n = d.u32().ok_or("short CALL_END")?;
                if end_seq != seq || n as usize != ords.len() {
                    return Err(format!("CALL_END {end_seq}/{n} does not match call {seq} with {} queries", ords.len()));
                }
                ords.sort_unstable();
                if ords.iter().enumerate().any(|(i, &o)| o != i as u32) {
                    return Err(format!("call {seq}: query ordinals are not 0..{n}"));
                }
                s.max_queries_in_call = s.max_queries_in_call.max(u64::from(n));
            }
            kind::CLIENT_COMMAND => s.client_commands += 1,
            kind::MARK => {
                let mut d = Dec(p);
                let (Some(t), Some(Some(l))) = (d.f32(), d.str()) else { return Err("bad MARK chunk".into()) };
                s.marks.push((t, String::from_utf8_lossy(l).into_owned()));
            }
            _ => {}
        }
    }
    if let Some((seq, _)) = open {
        // The server stopped inside a call or the last buffer was not flushed: report, do not fail.
        s.info.push(format!("unterminated call {seq} at end of stream"));
    }
    Ok(s)
}
