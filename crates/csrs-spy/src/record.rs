// SPDX-License-Identifier: GPL-3.0-or-later
//! Target-independent recording logic: the user-message state machine, the census table and the
//! `PM_Move` record format. The FFI layer (`ffi.rs`, i686 only) feeds these from the hooks.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::names::ENGINE_FUNCS;

/// First user-message id in this engine: `svc_lastmsg` is 59 (`engine/common/protocol.h:82`) and user
/// messages are numbered after it (`sv_game.c:3498`). Lower `msg_type` values are engine `svc_*`
/// messages the game sends itself (temp entities, for example).
pub const FIRST_USER_MSG: i32 = 60;

/// One argument of a network message, as the game wrote it (before the engine's wire encoding).
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Byte(i32),
    Char(i32),
    Short(i32),
    Long(i32),
    Angle(f32),
    Coord(f32),
    Str(Vec<u8>),
    Entity(i32),
}

/// A complete message, from `pfnMessageBegin` to `pfnMessageEnd`.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub time: f32,
    pub dest: i32,
    pub msg_type: i32,
    pub name: String,
    pub origin: Option<[f32; 3]>,
    /// Entity index of the target edict, or -1 when none was given.
    pub target: i32,
    pub args: Vec<Arg>,
}

impl Message {
    /// One JSON object per line. Floats keep their exact bit value (`{:?}` prints the shortest
    /// representation that reads back to the same f32).
    pub fn to_json(&self) -> String {
        let mut s = String::new();
        write!(s, "{{\"t\":{:?},\"dest\":{},\"type\":{},\"name\":{},\"target\":{}", self.time, self.dest, self.msg_type, json_str(self.name.as_bytes()), self.target).unwrap();
        if let Some(o) = self.origin {
            write!(s, ",\"origin\":[{:?},{:?},{:?}]", o[0], o[1], o[2]).unwrap();
        }
        s.push_str(",\"args\":");
        s.push_str(&args_json(&self.args));
        s.push('}');
        s
    }
}

/// Message arguments as a JSON array of `[kind, value]` pairs (the `args` of `messages.jsonl`).
pub fn args_json(args: &[Arg]) -> String {
    let mut s = String::from("[");
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        match a {
            Arg::Byte(v) => write!(s, "[\"byte\",{v}]"),
            Arg::Char(v) => write!(s, "[\"char\",{v}]"),
            Arg::Short(v) => write!(s, "[\"short\",{v}]"),
            Arg::Long(v) => write!(s, "[\"long\",{v}]"),
            Arg::Angle(v) => write!(s, "[\"angle\",{v:?}]"),
            Arg::Coord(v) => write!(s, "[\"coord\",{v:?}]"),
            Arg::Str(v) => write!(s, "[\"string\",{}]", json_str(v)),
            Arg::Entity(v) => write!(s, "[\"entity\",{v}]"),
        }
        .unwrap();
    }
    s.push(']');
    s
}

impl Arg {
    /// The bytes the engine appends to the message for this argument (`sv_game.c:2717-2830`,
    /// `net_buffer.c`): byte/char 1, short/entity 2 LE, long 4 LE, angle 1 (`(int)(v*256/360) & 255`),
    /// coord 2 LE (`(int)(v*8)`, or `rint(v)` with the "Big World Support" feature), string + NUL.
    pub fn wire(&self, large_coord: bool) -> Vec<u8> {
        match *self {
            Arg::Byte(v) | Arg::Char(v) => vec![v as u8],
            Arg::Short(v) | Arg::Entity(v) => (v as i16).to_le_bytes().to_vec(),
            Arg::Long(v) => v.to_le_bytes().to_vec(),
            Arg::Angle(v) => vec![((v * 256.0 / 360.0) as i32 & 255) as u8],
            Arg::Coord(v) => {
                let n = if large_coord { v.round_ties_even() as i32 } else { (v * 8.0) as i32 };
                (n as i16).to_le_bytes().to_vec()
            }
            Arg::Str(ref b) => {
                let mut w = b.clone();
                w.push(0);
                w
            }
        }
    }

    /// Kind and value as they appear in `messages.jsonl` (`["byte",1]`).
    pub fn from_json_pair(kind: &str, value: &serde_json::Value) -> Option<Arg> {
        let int = || value.as_i64().map(|v| v as i32);
        let float = || value.as_f64().map(|v| v as f32);
        Some(match kind {
            "byte" => Arg::Byte(int()?),
            "char" => Arg::Char(int()?),
            "short" => Arg::Short(int()?),
            "long" => Arg::Long(int()?),
            "entity" => Arg::Entity(int()?),
            "angle" => Arg::Angle(float()?),
            "coord" => Arg::Coord(float()?),
            "string" => Arg::Str(value.as_str()?.chars().map(|c| c as u32 as u8).collect()),
            _ => return None,
        })
    }
}

/// The payload bytes of a whole message (what the client's `READ_*` calls consume, in order).
pub fn payload(args: &[Arg], large_coord: bool) -> Vec<u8> {
    args.iter().flat_map(|a| a.wire(large_coord)).collect()
}

/// JSON string from raw bytes (game strings are not guaranteed UTF-8: invalid bytes become \u00XX).
pub fn json_str(bytes: &[u8]) -> String {
    let mut s = String::from("\"");
    for &b in bytes {
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            b'\n' => s.push_str("\\n"),
            0x20..=0x7e => s.push(b as char),
            _ => write!(s, "\\u{b:04x}").unwrap(),
        }
    }
    s.push('"');
    s
}

/// Tracks registered user messages and the message being built.
#[derive(Debug, Default)]
pub struct MessageRecorder {
    /// id -> (name, size declared at registration; -1 = variable)
    pub user_msgs: BTreeMap<i32, (String, i32)>,
    /// Messages seen per name (or `svc_<n>` for engine messages), recorded or not.
    pub counts: BTreeMap<String, u64>,
    /// At most this many messages are kept per name; the rest are only counted.
    pub keep_per_name: u64,
    current: Option<Message>,
    /// Write calls outside Begin/End (should stay 0).
    pub stray_writes: u64,
}

impl MessageRecorder {
    pub fn new(keep_per_name: u64) -> Self {
        Self { keep_per_name, ..Default::default() }
    }

    pub fn register(&mut self, id: i32, name: &str, size: i32) {
        if id > 0 {
            self.user_msgs.insert(id, (name.to_string(), size));
        }
    }

    pub fn name_of(&self, msg_type: i32) -> String {
        match self.user_msgs.get(&msg_type) {
            Some((name, _)) => name.clone(),
            None if msg_type < FIRST_USER_MSG => format!("svc_{msg_type}"),
            None => format!("unregistered_{msg_type}"),
        }
    }

    pub fn begin(&mut self, time: f32, dest: i32, msg_type: i32, origin: Option<[f32; 3]>, target: i32) {
        let name = self.name_of(msg_type);
        self.current = Some(Message { time, dest, msg_type, name, origin, target, args: Vec::new() });
    }

    /// The message being built (between `begin` and `end`).
    pub fn current(&self) -> Option<&Message> {
        self.current.as_ref()
    }

    pub fn write(&mut self, arg: Arg) {
        match &mut self.current {
            Some(m) => m.args.push(arg),
            None => self.stray_writes += 1,
        }
    }

    /// Ends the current message. Returns it when it should be kept (under the per-name cap).
    pub fn end(&mut self) -> Option<Message> {
        let m = self.current.take()?;
        let n = self.counts.entry(m.name.clone()).or_insert(0);
        *n += 1;
        (*n <= self.keep_per_name).then_some(m)
    }
}

/// Census table: one line per `enginefuncs_t` slot (index, name, calls), then a summary line.
pub fn census_tsv(counts: &[u32; 159]) -> String {
    let mut s = String::from("slot\tname\tcalls\n");
    for (i, (name, n)) in ENGINE_FUNCS.iter().zip(counts.iter()).enumerate() {
        writeln!(s, "{i}\t{name}\t{n}").unwrap();
    }
    let used = counts.iter().filter(|&&n| n > 0).count();
    let total: u64 = counts.iter().map(|&n| u64::from(n)).sum();
    writeln!(s, "# slots used at least once: {used} of {}; total calls: {total}", counts.len()).unwrap();
    s
}

/// i386 `playermove_t` layout, measured from the engine headers (`layout/run.sh`).
pub mod pm {
    pub const SIZE: usize = 325_072;
    /// Player state from the start of the struct through `numphysent` (`physents` starts here).
    pub const HEAD: usize = 592;
    pub const NUMMOVEENT: usize = 134_992;
    pub const NUMVISENT: usize = 149_332;
    pub const CMD: usize = 283_736;
    pub const CMD_SIZE: usize = 52;
    pub const NUMTOUCH: usize = 283_788;
    pub const PHYSINFO: usize = 324_592;
    pub const PHYSINFO_SIZE: usize = 256;
    pub const MOVEVARS_PTR: usize = 324_848;
    pub const MOVEVARS_SIZE: usize = 160;
    pub const PLAYER_MINS: usize = 324_852;
    /// `player_mins[4]` and `player_maxs[4]`, contiguous.
    pub const HULLS_SIZE: usize = 96;
    // Fields inside HEAD and inside `cmd` that the report reads (same measurement).
    pub const H_PLAYER_INDEX: usize = 0;
    pub const H_SERVER: usize = 4;
    pub const H_TIME: usize = 12;
    pub const H_FRAMETIME: usize = 16;
    pub const H_ORIGIN: usize = 56;
    pub const H_VELOCITY: usize = 92;
    pub const H_FLAGS: usize = 184;
    pub const H_USEHULL: usize = 188;
    pub const H_DEAD: usize = 208;
    pub const H_MOVETYPE: usize = 220;
    pub const H_ONGROUND: usize = 224;
    pub const H_WATERLEVEL: usize = 228;
    pub const H_MAXSPEED: usize = 500;
    pub const C_MSEC: usize = 2;
    pub const C_VIEWANGLES: usize = 4;
    pub const C_FORWARDMOVE: usize = 16;
    pub const C_BUTTONS: usize = 30;
}

/// `pmove.bin`: an 8-byte magic, a little-endian u32 record size, then fixed-size records.
pub const PM_MAGIC: &[u8; 8] = b"CSRSPM01";

/// Offsets of the parts inside one record.
pub mod rec {
    use super::pm;
    pub const BEFORE_HEAD: usize = 12;
    pub const CMD: usize = BEFORE_HEAD + pm::HEAD;
    pub const MOVEVARS: usize = CMD + pm::CMD_SIZE + 8 + pm::PHYSINFO_SIZE;
    pub const AFTER_HEAD: usize = MOVEVARS + pm::MOVEVARS_SIZE + pm::HULLS_SIZE;
    pub const NUMTOUCH: usize = AFTER_HEAD + pm::HEAD;
}

/// Record layout (all little-endian, as on i386):
///  u32 seq | i32 server | f32 time |
///  before: head[HEAD] cmd[CMD_SIZE] nummoveent i32 numvisent i32 physinfo[PHYSINFO_SIZE] movevars[MOVEVARS_SIZE] hulls[HULLS_SIZE] |
///  after:  head[HEAD] numtouch i32
pub const PM_RECORD_SIZE: usize =
    12 + pm::HEAD + pm::CMD_SIZE + 4 + 4 + pm::PHYSINFO_SIZE + pm::MOVEVARS_SIZE + pm::HULLS_SIZE + pm::HEAD + 4;

/// What `PM_Move` is given, copied before the call (the parts the record keeps).
pub struct PmBefore {
    pub head: [u8; pm::HEAD],
    pub cmd: [u8; pm::CMD_SIZE],
    pub nummoveent: i32,
    pub numvisent: i32,
    pub physinfo: [u8; pm::PHYSINFO_SIZE],
    pub movevars: [u8; pm::MOVEVARS_SIZE],
    pub hulls: [u8; pm::HULLS_SIZE],
}

pub fn pm_record(seq: u32, server: i32, time: f32, before: &PmBefore, after_head: &[u8; pm::HEAD], numtouch: i32) -> Vec<u8> {
    let mut r = Vec::with_capacity(PM_RECORD_SIZE);
    r.extend_from_slice(&seq.to_le_bytes());
    r.extend_from_slice(&server.to_le_bytes());
    r.extend_from_slice(&time.to_le_bytes());
    r.extend_from_slice(&before.head);
    r.extend_from_slice(&before.cmd);
    r.extend_from_slice(&before.nummoveent.to_le_bytes());
    r.extend_from_slice(&before.numvisent.to_le_bytes());
    r.extend_from_slice(&before.physinfo);
    r.extend_from_slice(&before.movevars);
    r.extend_from_slice(&before.hulls);
    r.extend_from_slice(after_head);
    r.extend_from_slice(&numtouch.to_le_bytes());
    debug_assert_eq!(r.len(), PM_RECORD_SIZE);
    r
}

pub fn pm_header() -> Vec<u8> {
    let mut h = PM_MAGIC.to_vec();
    h.extend_from_slice(&(PM_RECORD_SIZE as u32).to_le_bytes());
    h
}
