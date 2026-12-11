// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine-call log, format `csrs-calllog` version 1 (S4 task 2b, `docs/calllog-format.md`).
//!
//! Target-independent part: the JSON line builder and the nesting recorder. The FFI side
//! (`ffi_calllog.rs`, i686 only) feeds it from the hooks on both tables: the game library's calls into the
//! engine (`enginefuncs_t`) and the engine's calls into the game library (`DLL_FUNCTIONS`,
//! `NEW_DLL_FUNCTIONS`).
//!
//! One JSON object per line. A call that made no nested call is one `call` line; a call that did is an
//! `enter` line, the nested lines, and an `exit` line. Lines are written in the order the calls were
//! entered, so the file is the call order. References are stable across processes: entities as
//! `"index.serial:classname"`, strings by content, models by index and name; no pointer is recorded.
use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};
use std::io::Write;

use crate::record::json_str;

pub const FORMAT: &str = "csrs-calllog";
pub const VERSION: u32 = 1;
/// File name in the spy's output folder.
pub const FILE: &str = "calllog.jsonl";

/// An f32 as JSON: the shortest decimal that reads back to the same value (exact for every finite
/// f32); non-finite values as strings (`"NaN"`, `"inf"`, `"-inf"`), which JSON numbers cannot hold.
pub fn jf(v: f32) -> String {
    if v.is_finite() {
        format!("{v:?}")
    } else {
        format!("\"{v:?}\"")
    }
}

/// Builds the members of one JSON object (`"k":v,...`), in insertion order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct J(String);

impl J {
    fn key(&mut self, k: &str) -> &mut String {
        if !self.0.is_empty() {
            self.0.push(',');
        }
        self.0.push('"');
        self.0.push_str(k);
        self.0.push_str("\":");
        &mut self.0
    }
    /// An integer (or any value whose `Display` is a JSON literal).
    pub fn i(&mut self, k: &str, v: impl Display) -> &mut Self {
        write!(self.key(k), "{v}").unwrap();
        self
    }
    pub fn f(&mut self, k: &str, v: f32) -> &mut Self {
        let s = jf(v);
        self.key(k).push_str(&s);
        self
    }
    /// A vector, or `null` for a null pointer.
    pub fn v3(&mut self, k: &str, v: Option<[f32; 3]>) -> &mut Self {
        let s = match v {
            Some(v) => format!("[{},{},{}]", jf(v[0]), jf(v[1]), jf(v[2])),
            None => "null".into(),
        };
        self.key(k).push_str(&s);
        self
    }
    /// A byte string (game strings need not be UTF-8), or `null`.
    pub fn s(&mut self, k: &str, v: Option<&[u8]>) -> &mut Self {
        let s = v.map_or_else(|| "null".into(), json_str);
        self.key(k).push_str(&s);
        self
    }
    /// A value that is already JSON.
    pub fn raw(&mut self, k: &str, json: &str) -> &mut Self {
        self.key(k).push_str(json);
        self
    }
    pub fn hex(&mut self, k: &str, bytes: &[u8]) -> &mut Self {
        let mut s = String::with_capacity(bytes.len() * 2 + 2);
        s.push('"');
        for b in bytes {
            write!(s, "{b:02x}").unwrap();
        }
        s.push('"');
        self.key(k).push_str(&s);
        self
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The object, braces included.
    pub fn obj(&self) -> String {
        format!("{{{}}}", self.0)
    }
}

struct Open {
    name: String,
    args: String,
    /// Simulation time at entry, kept for depth-0 lines.
    t: Option<f32>,
    written: bool,
}

/// Turns enter/exit pairs into lines (see the module comment). Never calls out; the caller holds it
/// only between its own calls into the engine or the game.
pub struct Log<W: Write> {
    w: W,
    stack: Vec<Open>,
    /// Lines written.
    pub lines: u64,
    /// Calls recorded per function name (`eng.TraceLine`, `dll.Spawn`, ...).
    pub calls: BTreeMap<String, u64>,
    /// Summarized functions: (name, result) -> calls. These get no line per call.
    pub summarized: BTreeMap<(String, String), u64>,
    pub max_depth: usize,
    /// Exits without a matching enter (should stay 0).
    pub unmatched: u64,
}

impl<W: Write> Log<W> {
    pub fn new(w: W) -> Self {
        Self { w, stack: Vec::new(), lines: 0, calls: BTreeMap::new(), summarized: BTreeMap::new(), max_depth: 0, unmatched: 0 }
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    fn line(&mut self, s: &str) {
        let _ = self.w.write_all(s.as_bytes());
        let _ = self.w.write_all(b"\n");
        self.lines += 1;
    }

    fn head(d: usize, kind: &str, name: &str, t: Option<f32>) -> String {
        let mut s = format!("{{\"d\":{d},\"k\":\"{kind}\",\"fn\":\"{name}\"");
        if let (0, Some(t)) = (d, t) {
            write!(s, ",\"t\":{}", jf(t)).unwrap();
        }
        s
    }

    /// Writes the enter lines of open calls that have none yet (a nested line is about to follow).
    fn flush_pending(&mut self) {
        let Some(first) = self.stack.iter().position(|o| !o.written) else { return };
        for d in first..self.stack.len() {
            let o = &self.stack[d];
            let mut s = Self::head(d, "enter", &o.name, o.t);
            if !o.args.is_empty() {
                write!(s, ",\"a\":{{{}}}", o.args).unwrap();
            }
            s.push('}');
            self.line(&s);
            self.stack[d].written = true;
        }
    }

    /// The header line: format, version and whatever the recorder adds.
    pub fn header(&mut self, info: &J) {
        let mut j = J::default();
        j.raw("k", "\"info\"").raw("format", &format!("\"{FORMAT}\"")).i("version", VERSION);
        let mut s = j.obj();
        if !info.is_empty() {
            s.pop();
            s.push(',');
            s.push_str(&info.0);
            s.push('}');
        }
        self.line(&s);
    }

    /// A call is entered. `t`: simulation time (written only on depth-0 lines).
    pub fn enter(&mut self, name: &str, args: &J, t: Option<f32>) {
        self.flush_pending();
        *self.calls.entry(name.to_string()).or_insert(0) += 1;
        self.stack.push(Open { name: name.to_string(), args: args.0.clone(), t, written: false });
        self.max_depth = self.max_depth.max(self.stack.len());
    }

    /// The innermost open call returns.
    pub fn exit(&mut self, ret: &J) {
        let Some(o) = self.stack.pop() else {
            self.unmatched += 1;
            let mut s = String::from("{\"k\":\"exit\",\"unmatched\":1");
            if !ret.is_empty() {
                write!(s, ",\"r\":{{{}}}", ret.0).unwrap();
            }
            s.push('}');
            self.line(&s);
            return;
        };
        let d = self.stack.len();
        let mut s = Self::head(d, if o.written { "exit" } else { "call" }, &o.name, if o.written { None } else { o.t });
        if !o.written && !o.args.is_empty() {
            write!(s, ",\"a\":{{{}}}", o.args).unwrap();
        }
        if !ret.is_empty() {
            write!(s, ",\"r\":{{{}}}", ret.0).unwrap();
        }
        s.push('}');
        self.line(&s);
    }

    /// A call that cannot nest (its arguments and results are known together).
    pub fn leaf(&mut self, name: &str, args: &J, ret: &J, t: Option<f32>) {
        self.enter(name, args, t);
        self.exit(ret);
    }

    /// A line that is not a call (`frame`, `note`, ...): `{"k":kind,...body}`.
    pub fn event(&mut self, kind: &str, body: &J) {
        self.flush_pending();
        let mut s = format!("{{\"k\":\"{kind}\"");
        if !body.is_empty() {
            s.push(',');
            s.push_str(&body.0);
        }
        s.push('}');
        self.line(&s);
    }

    /// Counts a summarized call by its result (no line).
    pub fn summarize(&mut self, name: &str, result: String) {
        *self.summarized.entry((name.to_string(), result)).or_insert(0) += 1;
    }

    /// `name \t result \t calls` for the summarized functions, then the totals.
    pub fn summary_tsv(&self) -> String {
        let mut s = String::from("fn\tresult\tcalls\n");
        for ((name, r), n) in &self.summarized {
            writeln!(s, "{name}\t{r}\t{n}").unwrap();
        }
        writeln!(s, "# lines {}; max depth {}; open calls {}; unmatched exits {}", self.lines, self.max_depth, self.stack.len(), self.unmatched).unwrap();
        s
    }

    pub fn flush(&mut self) {
        let _ = self.w.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(log: Log<Vec<u8>>) -> Vec<String> {
        String::from_utf8(log.w).unwrap().lines().map(str::to_string).collect()
    }

    #[test]
    fn nesting_becomes_enter_exit_and_leaves_one_line() {
        let mut log = Log::new(Vec::new());
        let mut a = J::default();
        a.raw("e", "\"5.1:func_door\"");
        log.enter("dll.Spawn", &a, Some(1.5));
        let mut r = J::default();
        r.i("r", 3);
        let mut b = J::default();
        b.s("name", Some(b"models/a.mdl"));
        log.leaf("eng.PrecacheModel", &b, &r, Some(1.5));
        let mut r0 = J::default();
        r0.i("r", 0);
        log.exit(&r0);
        log.leaf("eng.Time", &J::default(), &J::default(), Some(2.0));
        let lines = text(log);
        assert_eq!(
            lines,
            [
                r#"{"d":0,"k":"enter","fn":"dll.Spawn","t":1.5,"a":{"e":"5.1:func_door"}}"#,
                r#"{"d":1,"k":"call","fn":"eng.PrecacheModel","a":{"name":"models/a.mdl"},"r":{"r":3}}"#,
                r#"{"d":0,"k":"exit","fn":"dll.Spawn","r":{"r":0}}"#,
                r#"{"d":0,"k":"call","fn":"eng.Time","t":2.0}"#,
            ]
        );
    }

    #[test]
    fn pending_enters_are_written_outermost_first() {
        let mut log = Log::new(Vec::new());
        log.enter("dll.StartFrame", &J::default(), Some(0.0));
        log.enter("eng.RemoveEntity", &J::default(), None);
        log.event("note", J::default().s("text", Some(b"x")));
        log.exit(&J::default());
        log.exit(&J::default());
        assert_eq!(log.max_depth, 2);
        let lines = text(log);
        assert_eq!(lines[0], r#"{"d":0,"k":"enter","fn":"dll.StartFrame","t":0.0}"#);
        assert_eq!(lines[1], r#"{"d":1,"k":"enter","fn":"eng.RemoveEntity"}"#);
        assert_eq!(lines[2], r#"{"k":"note","text":"x"}"#);
        assert_eq!(lines[3], r#"{"d":1,"k":"exit","fn":"eng.RemoveEntity"}"#);
        assert_eq!(lines[4], r#"{"d":0,"k":"exit","fn":"dll.StartFrame"}"#);
    }

    #[test]
    fn values_are_valid_json_and_exact() {
        let mut j = J::default();
        j.f("x", 0.1).f("n", f32::NAN).f("z", -0.0).v3("v", Some([1.0, f32::INFINITY, 1e-40])).v3("p", None).s("s", Some(b"a\"\xff")).hex("h", &[0, 255]);
        let v: serde_json::Value = serde_json::from_str(&j.obj()).unwrap();
        assert_eq!(v["x"].as_f64().unwrap() as f32, 0.1f32);
        assert_eq!(v["n"], "NaN");
        assert_eq!(v["v"][1], "inf");
        assert_eq!(v["v"][2].as_f64().unwrap() as f32, 1e-40f32);
        assert!(v["p"].is_null());
        assert_eq!(v["h"], "00ff");
        assert_eq!((v["z"].as_f64().unwrap() as f32).to_bits(), (-0.0f32).to_bits());
    }

    #[test]
    fn header_and_unmatched_exit() {
        let mut log = Log::new(Vec::new());
        log.header(J::default().s("reference", Some(b"r")));
        log.exit(&J::default());
        log.summarize("eng.IsCareerMatch", "0".into());
        log.summarize("eng.IsCareerMatch", "0".into());
        assert_eq!(log.unmatched, 1);
        assert!(log.summary_tsv().contains("eng.IsCareerMatch\t0\t2"));
        let lines = text(log);
        assert_eq!(lines[0], r#"{"k":"info","format":"csrs-calllog","version":1,"reference":"r"}"#);
        assert_eq!(lines[1], r#"{"k":"exit","unmatched":1}"#);
    }
}
