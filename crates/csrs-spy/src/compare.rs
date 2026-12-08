// SPDX-License-Identifier: GPL-3.0-or-later
//! Comparison of a replayed movement call with its recording (`docs/float-determinism.md`).
//!
//! **Strict** is the pass criterion: every query argument and every byte of the state after the call
//! equal the recording. When they do not, the **diagnostics** decode both sides into named, typed
//! fields and report, per float field, the ULP distance and the absolute error. A call is
//! *exact*, *numeric* (only float fields differ, the same functions are called in the same order
//! with the same integer arguments and results) or *logic* (anything else). Diagnostics never turn a
//! failure into a pass. Target-independent.

use std::collections::BTreeMap;

use crate::pmq::{Dec, Fn};

// ---- distances ----------------------------------------------------------------------------------

/// Distance in units in the last place between two f32 values: the number of representable floats
/// between them. Equal bit patterns 0; +0 and -0 count as 0 apart only through the ordering below
/// (they are adjacent: 1). Any NaN against a non-NaN: `u64::MAX`; two NaNs: 0.
pub fn ulp32(a: f32, b: f32) -> u64 {
    if a.is_nan() || b.is_nan() {
        return if a.is_nan() && b.is_nan() { 0 } else { u64::MAX };
    }
    let ord = |x: f32| {
        let i = x.to_bits() as i32;
        if i < 0 { i64::from(i32::MIN) - i64::from(i) - 1 } else { i64::from(i) }
    };
    (ord(a) - ord(b)).unsigned_abs()
}

/// The same for f64.
pub fn ulp64(a: f64, b: f64) -> u64 {
    if a.is_nan() || b.is_nan() {
        return if a.is_nan() && b.is_nan() { 0 } else { u64::MAX };
    }
    let ord = |x: f64| {
        let i = x.to_bits() as i64;
        if i < 0 { i128::from(i64::MIN) - i128::from(i) - 1 } else { i128::from(i) }
    };
    u64::try_from((ord(a) - ord(b)).unsigned_abs()).unwrap_or(u64::MAX)
}

// ---- typed values -------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Int(i64),
    F32(f32),
    F64(f64),
    Str(Option<Vec<u8>>),
    Ptr(u32),
    Bytes(Vec<u8>),
}

impl Val {
    /// Bit-for-bit equality (floats by bit pattern).
    pub fn same(&self, o: &Val) -> bool {
        match (self, o) {
            (Val::F32(a), Val::F32(b)) => a.to_bits() == b.to_bits(),
            (Val::F64(a), Val::F64(b)) => a.to_bits() == b.to_bits(),
            _ => self == o,
        }
    }
    pub fn show(&self) -> String {
        match self {
            Val::Int(v) => v.to_string(),
            Val::F32(v) => format!("{v:?} (0x{:08x})", v.to_bits()),
            Val::F64(v) => format!("{v:?}"),
            Val::Str(None) => "null".into(),
            Val::Str(Some(s)) => format!("{:?}", String::from_utf8_lossy(s)),
            Val::Ptr(p) => format!("0x{p:08x}"),
            Val::Bytes(b) => format!("{} bytes", b.len()),
        }
    }
}

pub type Fields = Vec<(String, Val)>;

/// A field of `playermove_t` before `physents` (offsets checked against the engine headers by
/// `layout/head-fields.c`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Int,
    Float,
    Vec3,
    /// A C string in a fixed buffer of this many bytes.
    CStr(usize),
    /// One byte, then padding up to 4.
    Char,
}

pub const HEAD_FIELDS: &[(&str, usize, Kind)] = &[
    ("player_index", 0, Kind::Int),
    ("server", 4, Kind::Int),
    ("multiplayer", 8, Kind::Int),
    ("time", 12, Kind::Float),
    ("frametime", 16, Kind::Float),
    ("forward", 20, Kind::Vec3),
    ("right", 32, Kind::Vec3),
    ("up", 44, Kind::Vec3),
    ("origin", 56, Kind::Vec3),
    ("angles", 68, Kind::Vec3),
    ("oldangles", 80, Kind::Vec3),
    ("velocity", 92, Kind::Vec3),
    ("movedir", 104, Kind::Vec3),
    ("basevelocity", 116, Kind::Vec3),
    ("view_ofs", 128, Kind::Vec3),
    ("flDuckTime", 140, Kind::Float),
    ("bInDuck", 144, Kind::Int),
    ("flTimeStepSound", 148, Kind::Int),
    ("iStepLeft", 152, Kind::Int),
    ("flFallVelocity", 156, Kind::Float),
    ("punchangle", 160, Kind::Vec3),
    ("flSwimTime", 172, Kind::Float),
    ("flNextPrimaryAttack", 176, Kind::Float),
    ("effects", 180, Kind::Int),
    ("flags", 184, Kind::Int),
    ("usehull", 188, Kind::Int),
    ("gravity", 192, Kind::Float),
    ("friction", 196, Kind::Float),
    ("oldbuttons", 200, Kind::Int),
    ("waterjumptime", 204, Kind::Float),
    ("dead", 208, Kind::Int),
    ("deadflag", 212, Kind::Int),
    ("spectator", 216, Kind::Int),
    ("movetype", 220, Kind::Int),
    ("onground", 224, Kind::Int),
    ("waterlevel", 228, Kind::Int),
    ("watertype", 232, Kind::Int),
    ("oldwaterlevel", 236, Kind::Int),
    ("sztexturename", 240, Kind::CStr(256)),
    ("chtexturetype", 496, Kind::Char),
    ("maxspeed", 500, Kind::Float),
    ("clientmaxspeed", 504, Kind::Float),
    ("iuser1", 508, Kind::Int),
    ("iuser2", 512, Kind::Int),
    ("iuser3", 516, Kind::Int),
    ("iuser4", 520, Kind::Int),
    ("fuser1", 524, Kind::Float),
    ("fuser2", 528, Kind::Float),
    ("fuser3", 532, Kind::Float),
    ("fuser4", 536, Kind::Float),
    ("vuser1", 540, Kind::Vec3),
    ("vuser2", 552, Kind::Vec3),
    ("vuser3", 564, Kind::Vec3),
    ("vuser4", 576, Kind::Vec3),
    ("numphysent", 588, Kind::Int),
];

fn i32_at(b: &[u8], o: usize) -> i32 {
    b.get(o..o + 4).map_or(0, |s| i32::from_le_bytes(s.try_into().unwrap()))
}
fn f32_at(b: &[u8], o: usize) -> f32 {
    b.get(o..o + 4).map_or(f32::NAN, |s| f32::from_le_bytes(s.try_into().unwrap()))
}

/// Decodes the player state (the first `pm::HEAD` bytes). Every byte is covered: the bytes after a
/// string's terminator and the padding after `chtexturetype` are fields of their own.
pub fn decode_head(h: &[u8]) -> Fields {
    let mut out = Fields::new();
    for &(name, o, k) in HEAD_FIELDS {
        match k {
            Kind::Int => out.push((name.into(), Val::Int(i32_at(h, o).into()))),
            Kind::Float => out.push((name.into(), Val::F32(f32_at(h, o)))),
            Kind::Vec3 => {
                for i in 0..3 {
                    out.push((format!("{name}[{i}]"), Val::F32(f32_at(h, o + 4 * i))));
                }
            }
            Kind::CStr(n) => {
                let b = h.get(o..o + n).unwrap_or_default();
                let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                out.push((name.into(), Val::Str(Some(b[..end].to_vec()))));
                out.push((format!("{name}(after the terminator)"), Val::Bytes(b[end.min(b.len())..].to_vec())));
            }
            Kind::Char => {
                out.push((name.into(), Val::Int(h.get(o).copied().unwrap_or(0).into())));
                out.push((format!("{name}(padding)"), Val::Bytes(h.get(o + 1..o + 4).unwrap_or_default().to_vec())));
            }
        }
    }
    out
}

/// A `pmtrace_t` (68 bytes, i386).
pub fn decode_pmtrace(prefix: &str, t: &[u8], out: &mut Fields) {
    let int = |o| Val::Int(i32_at(t, o).into());
    let flt = |o| Val::F32(f32_at(t, o));
    for (n, o) in [("allsolid", 0), ("startsolid", 4), ("inopen", 8), ("inwater", 12)] {
        out.push((format!("{prefix}.{n}"), int(o)));
    }
    out.push((format!("{prefix}.fraction"), flt(16)));
    for i in 0..3 {
        out.push((format!("{prefix}.endpos[{i}]"), flt(20 + 4 * i)));
    }
    for i in 0..3 {
        out.push((format!("{prefix}.plane.normal[{i}]"), flt(32 + 4 * i)));
    }
    out.push((format!("{prefix}.plane.dist"), flt(44)));
    out.push((format!("{prefix}.ent"), int(48)));
    for i in 0..3 {
        out.push((format!("{prefix}.deltavelocity[{i}]"), flt(52 + 4 * i)));
    }
    out.push((format!("{prefix}.hitgroup"), int(64)));
}

/// An engine `trace_t` (56 bytes, i386): the `ent` field is a pointer into the engine.
fn decode_trace_t(prefix: &str, t: &[u8], out: &mut Fields) {
    let int = |o| Val::Int(i32_at(t, o).into());
    let flt = |o| Val::F32(f32_at(t, o));
    for (n, o) in [("allsolid", 0), ("startsolid", 4), ("inopen", 8), ("inwater", 12)] {
        out.push((format!("{prefix}.{n}"), int(o)));
    }
    out.push((format!("{prefix}.fraction"), flt(16)));
    for i in 0..3 {
        out.push((format!("{prefix}.endpos[{i}]"), flt(20 + 4 * i)));
    }
    for i in 0..3 {
        out.push((format!("{prefix}.plane.normal[{i}]"), flt(32 + 4 * i)));
    }
    out.push((format!("{prefix}.plane.dist"), flt(44)));
    out.push((format!("{prefix}.ent"), Val::Ptr(i32_at(t, 48) as u32)));
    out.push((format!("{prefix}.hitgroup"), int(52)));
}

/// Decodes a query's arguments (`args`) or result (`res`) by the layouts the spy writes
/// (`src/ffi_pm.rs`). None if the bytes do not fit the layout.
pub fn decode_query(fn_id: u16, args: &[u8], res: &[u8]) -> Option<(Fields, Fields)> {
    Some((decode_args(fn_id, args)?, decode_result(fn_id, res)?))
}

pub fn decode_args(fn_id: u16, args: &[u8]) -> Option<Fields> {
    decode(fn_id, args, ARGS)
}

pub fn decode_result(fn_id: u16, res: &[u8]) -> Option<Fields> {
    decode(fn_id, res, RESULTS)
}

const ARGS: bool = true;
const RESULTS: bool = false;

/// Specs: space-separated `name:type`. Types: i (i32), u8, u16, f (f32), d (f64), v3, ov3 (u8
/// present + v3), s (string), model (pointer, name, type), hull (pointer, handle, present, data),
/// phys (list, index or raw pointer), ptr (u32), tr (pmtrace_t), tr? (pmtrace_t if bytes remain),
/// tt? (trace_t if bytes remain), i? (i32 if bytes remain), sha? (u8 present + 32 bytes).
fn spec(fn_id: u16, args: bool) -> Option<&'static str> {
    use Fn::*;
    let f = crate::pmq::fn_info(fn_id)?.0;
    Some(match (f, args) {
        (InfoValueForKey, ARGS) => "info:s key:s",
        (InfoValueForKey, RESULTS) => "value:s",
        (Particle, ARGS) => "origin:ov3 color:i life:f zpos:i zvel:i",
        (TestPlayerPosition | TestPlayerPositionEx, RESULTS) => "hitent:i trace:tr?",
        (TestPlayerPosition, ARGS) => "pos:v3 want_trace:u8",
        (TestPlayerPositionEx, ARGS) => "pos:v3 want_trace:u8 filter:u8",
        (ConNPrintf | ConDPrintf | ConPrintf, ARGS) => "format:s",
        (SysFloatTime, RESULTS) => "time:d",
        (StuckTouch, ARGS) => "hitent:i has_trace:u8 trace:tr?",
        (PointContents, ARGS) => "p:v3 want_true:u8",
        (PointContents, RESULTS) => "contents:i truecontents:i?",
        (TruePointContents, ARGS) => "p:v3",
        (TruePointContents | HullPointContents | GetModelType | ComFileSize | Filter, RESULTS) => "r:i",
        (HullPointContents, ARGS) => "hull:hull num:i p:v3",
        (PlayerTrace, ARGS) => "start:v3 end:v3 flags:i ignore_pe:i",
        (PlayerTraceEx, ARGS) => "start:v3 end:v3 flags:i filter:u8",
        (PlayerTrace | PlayerTraceEx, RESULTS) => "trace:tr",
        (TraceLine, ARGS) => "start:v3 end:v3 flags:i usehull:i ignore_pe:i",
        (TraceLineEx, ARGS) => "start:v3 end:v3 flags:i usehull:i filter:u8",
        (TraceLine | TraceLineEx, RESULTS) => "present:u8 trace:tr?",
        (RandomLong, ARGS) => "lo:i hi:i",
        (RandomLong, RESULTS) => "r:i",
        (RandomFloat, ARGS) => "lo:f hi:f",
        (RandomFloat, RESULTS) => "r:f",
        (GetModelType | GetModelBounds, ARGS) => "model:model",
        (GetModelBounds, RESULTS) => "mins:ov3 maxs:ov3",
        (HullForBsp, ARGS) => "pe:phys",
        (HullForBsp, RESULTS) => "hull:hull offset:ov3",
        (TraceModel, ARGS) => "pe:phys start:v3 end:v3 want_trace:u8",
        (TraceModel, RESULTS) => "fraction:f trace:tt?",
        (ComFileSize, ARGS) => "name:s",
        (ComLoadFile, ARGS) => "path:s usehunk:i want_len:u8",
        (ComLoadFile, RESULTS) => "buffer:ptr len:i sha256:sha?",
        (ComFreeFile, ARGS) => "buffer:ptr",
        (Memfgets, ARGS) => "mem:ptr size:i pos:i bufsize:i",
        (Memfgets, RESULTS) => "present:u8 pos:i line:s",
        (PlaySound, ARGS) => "channel:i sample:s volume:f attenuation:f flags:i pitch:i",
        (TraceTexture | TraceSurface, ARGS) => "ground:i start:v3 end:v3",
        (TraceTexture, RESULTS) => "texture:s",
        (TraceSurface, RESULTS) => "surface:ptr",
        (PlaybackEventFull, ARGS) => "flags:i client:i event:u16 delay:f origin:ov3 angles:ov3 f1:f f2:f i1:i i2:i b1:i b2:i",
        (Filter, ARGS) => "pe:phys",
        _ => "",
    })
}

fn decode(fn_id: u16, b: &[u8], args: bool) -> Option<Fields> {
    let spec = spec(fn_id, args)?;
    let mut d = Dec(b);
    let mut out = Fields::new();
    for item in spec.split_whitespace() {
        let (name, ty) = item.split_once(':')?;
        match ty {
            "i" => out.push((name.into(), Val::Int(d.i32()?.into()))),
            "i?" => {
                if !d.0.is_empty() {
                    out.push((name.into(), Val::Int(d.i32()?.into())));
                }
            }
            "u8" => out.push((name.into(), Val::Int(d.u8()?.into()))),
            "u16" => out.push((name.into(), Val::Int(d.u16()?.into()))),
            "f" => out.push((name.into(), Val::F32(d.f32()?))),
            "d" => out.push((name.into(), Val::F64(f64::from_le_bytes(d.take(8)?.try_into().ok()?)))),
            "ptr" => out.push((name.into(), Val::Ptr(d.u32()?))),
            "s" => out.push((name.into(), Val::Str(d.str()?.map(|s| s.to_vec())))),
            "v3" | "ov3" => {
                if ty == "ov3" {
                    let present = d.u8()?;
                    out.push((format!("{name}.present"), Val::Int(present.into())));
                    if present == 0 {
                        continue;
                    }
                }
                for i in 0..3 {
                    out.push((format!("{name}[{i}]"), Val::F32(d.f32()?)));
                }
            }
            "model" => {
                out.push((format!("{name}.ptr"), Val::Ptr(d.u32()?)));
                out.push((format!("{name}.name"), Val::Str(d.str()?.map(|s| s.to_vec()))));
                out.push((format!("{name}.type"), Val::Int(d.i32()?.into())));
            }
            "hull" => {
                out.push((format!("{name}.ptr"), Val::Ptr(d.u32()?)));
                out.push((format!("{name}.handle"), Val::Int(d.i32()?.into())));
                let present = d.u8()?;
                out.push((format!("{name}.present"), Val::Int(present.into())));
                if present == 1 {
                    out.push((format!("{name}.firstclipnode"), Val::Int(d.i32()?.into())));
                    out.push((format!("{name}.lastclipnode"), Val::Int(d.i32()?.into())));
                    for i in 0..3 {
                        out.push((format!("{name}.clip_mins[{i}]"), Val::F32(d.f32()?)));
                    }
                    for i in 0..3 {
                        out.push((format!("{name}.clip_maxs[{i}]"), Val::F32(d.f32()?)));
                    }
                }
            }
            "phys" => {
                let list = d.u8()?;
                let v = d.u32()?;
                if list == 0xFF {
                    out.push((format!("{name}.raw"), Val::Ptr(v)));
                } else {
                    out.push((format!("{name}.list"), Val::Int(list.into())));
                    out.push((format!("{name}.index"), Val::Int(v.into())));
                }
            }
            "tr" => decode_pmtrace(name, d.take(68)?, &mut out),
            "tr?" => {
                if !d.0.is_empty() {
                    decode_pmtrace(name, d.take(68)?, &mut out);
                }
            }
            "tt?" => {
                if !d.0.is_empty() {
                    decode_trace_t(name, d.take(56)?, &mut out);
                }
            }
            "sha?" => {
                if d.u8()? == 1 {
                    out.push((name.into(), Val::Bytes(d.take(32)?.to_vec())));
                }
            }
            _ => return None,
        }
    }
    d.0.is_empty().then_some(out)
}

// ---- differences --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDiff {
    pub name: String,
    pub expected: Val,
    pub actual: Val,
    /// For floats: distance in ULP (`u64::MAX` for NaN against a number) and absolute error.
    pub ulp: Option<u64>,
    pub abs: Option<f64>,
}

impl FieldDiff {
    /// A float that differs only in value (not NaN against a number).
    pub fn is_numeric(&self) -> bool {
        self.ulp.is_some_and(|u| u != u64::MAX)
    }
}

/// Field-by-field differences between two decoded lists. A different set of field names (for
/// example a trace present on one side only) is one non-numeric difference named `(layout)`.
pub fn diff(expected: &Fields, actual: &Fields) -> Vec<FieldDiff> {
    let names = |f: &Fields| f.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
    if names(expected) != names(actual) {
        return vec![FieldDiff {
            name: "(layout)".into(),
            expected: Val::Str(Some(names(expected).join(",").into_bytes())),
            actual: Val::Str(Some(names(actual).join(",").into_bytes())),
            ulp: None,
            abs: None,
        }];
    }
    let mut out = Vec::new();
    for ((n, e), (_, a)) in expected.iter().zip(actual) {
        if e.same(a) {
            continue;
        }
        let (ulp, abs) = match (e, a) {
            (Val::F32(x), Val::F32(y)) => (Some(ulp32(*x, *y)), Some((f64::from(*x) - f64::from(*y)).abs())),
            (Val::F64(x), Val::F64(y)) => (Some(ulp64(*x, *y)), Some((x - y).abs())),
            _ => (None, None),
        };
        out.push(FieldDiff { name: n.clone(), expected: e.clone(), actual: a.clone(), ulp, abs });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallClass {
    Exact,
    Numeric,
    Logic,
}

/// What went wrong in one call, in the order found.
#[derive(Debug, Default)]
pub struct CallReport {
    pub seq: u32,
    /// (where, difference): where is `state`, `touch[i]` or `query <ordinal> <function>`.
    pub diffs: Vec<(String, FieldDiff)>,
    /// Structural problems: wrong function, missing or extra queries, unsupported callbacks.
    pub logic: Vec<String>,
    /// Queries answered from the recording although their arguments differed numerically.
    pub answered_under_drift: u32,
}

impl CallReport {
    pub fn class(&self) -> CallClass {
        if !self.logic.is_empty() || self.diffs.iter().any(|d| !d.1.is_numeric()) {
            CallClass::Logic
        } else if self.diffs.is_empty() {
            CallClass::Exact
        } else {
            CallClass::Numeric
        }
    }
}

/// ULP histogram buckets.
pub const BUCKETS: [&str; 7] = ["1", "2-3", "4-15", "16-255", "256-65535", ">=65536", "NaN vs number"];

fn bucket(ulp: u64) -> usize {
    match ulp {
        u64::MAX => 6,
        0..=1 => 0,
        2..=3 => 1,
        4..=15 => 2,
        16..=255 => 3,
        256..=65535 => 4,
        _ => 5,
    }
}

#[derive(Debug, Default, Clone)]
pub struct FieldStat {
    pub count: u64,
    pub max_ulp: u64,
    pub max_abs: f64,
    /// Call with the largest ULP distance, and the two values there.
    pub worst: Option<(u32, String, String)>,
    pub hist: [u64; 7],
}

/// Totals over a replay.
#[derive(Debug, Default)]
pub struct Stats {
    pub calls: u64,
    pub by_class: BTreeMap<CallClass, u64>,
    /// Per field name, numeric differences only (`state.velocity[0]`, `PM_PlayerTrace.end[2]`, ...).
    pub fields: BTreeMap<String, FieldStat>,
    /// Non-numeric differences per field name or structural message kind.
    pub logic_kinds: BTreeMap<String, u64>,
    pub answered_under_drift: u64,
    /// The first logic calls (seq, segment label, details), up to `keep`.
    pub first_logic: Vec<(u32, String, Vec<String>)>,
    pub keep: usize,
}

impl Stats {
    pub fn new(keep: usize) -> Self {
        Stats { keep, ..Default::default() }
    }

    pub fn add(&mut self, r: &CallReport, segment: &str) {
        self.calls += 1;
        let class = r.class();
        *self.by_class.entry(class).or_default() += 1;
        self.answered_under_drift += u64::from(r.answered_under_drift);
        for (place, d) in &r.diffs {
            let key = format!("{}.{}", place_kind(place), d.name);
            if d.is_numeric() {
                let s = self.fields.entry(key).or_default();
                let u = d.ulp.unwrap_or(0);
                s.count += 1;
                s.hist[bucket(u)] += 1;
                if u >= s.max_ulp {
                    s.max_ulp = u;
                    s.worst = Some((r.seq, d.expected.show(), d.actual.show()));
                }
                s.max_abs = s.max_abs.max(d.abs.unwrap_or(0.0));
            } else {
                *self.logic_kinds.entry(key).or_default() += 1;
            }
        }
        for m in &r.logic {
            let k = m.split(':').next().unwrap_or(m).to_string();
            *self.logic_kinds.entry(k).or_default() += 1;
        }
        if class == CallClass::Logic && self.first_logic.len() < self.keep {
            let mut lines: Vec<String> = r.logic.clone();
            for (place, d) in &r.diffs {
                lines.push(format!(
                    "{place}: {} expected {} actual {}{}",
                    d.name,
                    d.expected.show(),
                    d.actual.show(),
                    d.ulp.filter(|&u| u != u64::MAX).map(|u| format!(" ({u} ulp)")).unwrap_or_default()
                ));
            }
            self.first_logic.push((r.seq, segment.to_string(), lines));
        }
    }
}

/// `query 12 PM_PlayerTrace` becomes `PM_PlayerTrace`; `touch[3]` becomes `touch`.
fn place_kind(place: &str) -> String {
    if let Some(rest) = place.strip_prefix("query ") {
        return rest.split_whitespace().nth(1).unwrap_or(rest).to_string();
    }
    place.split('[').next().unwrap_or(place).to_string()
}
