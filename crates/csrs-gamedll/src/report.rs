// SPDX-License-Identifier: GPL-3.0-or-later
//! What the adapter saw, kept per thread: every engine-slot call, every slot that is not implemented
//! ("unsupported": logged and counted, never silent), calls refused for lack of a context, pointers from C that name
//! no record, panics caught at the boundary, strings that could not be read, and a call log in the shape of the C
//! engine's (`docs/calllog-format.md`: names and nesting, so a Rust-hosted map load can be compared with the
//! reference's).

use std::cell::RefCell;
use std::fmt::Write as _;

use csrs_abi::names::ENGINE_FUNCS;

/// Slots in `enginefuncs_t`.
pub const SLOTS: usize = 159;

/// Notes kept in full; later ones are only counted.
const MAX_NOTES: usize = 400;

/// One line of the adapter's call log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub depth: u32,
    /// `dll.Spawn`, `eng.SetModel`, `new.OnFreeEntPrivateData`, as the C engine's call log names them.
    pub name: String,
    /// The edict the call is about, as `index.serial`, when it has one.
    pub entity: Option<(u16, u32)>,
    /// The call's main argument as the C reference log gives it (a class name, a model, a cvar, `key=value` for
    /// `KeyValue`, `lo hi` for a random draw).
    pub arg: Option<String>,
    /// What the call answered, where the reference log records it and it matters for what follows: a precache or
    /// message index, a decal index, a cvar value, the entity `CreateNamedEntity` made, a file's length or `null`.
    pub result: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub calls: [u64; SLOTS],
    pub unsupported: [u64; SLOTS],
    pub refused: [u64; SLOTS],
    /// Calls that named no record, passed null where C needs a value, or broke the message protocol.
    pub bad_args: [u64; SLOTS],
    /// Calls that did only part of what the C engine does (named in a note: `ServerCommand` without a command
    /// buffer, `AddServerCommand` without a console).
    pub partial: [u64; SLOTS],
    pub panics: Vec<String>,
    pub notes: Vec<String>,
    pub notes_dropped: u64,
    /// `string_t` values that named no memory the adapter knows (read as empty).
    pub unresolved_strings: u64,
    /// Strings that were not UTF-8 (read as empty).
    pub non_utf8_strings: u64,
    /// `ALLOC_STRING` refused because the arena was full.
    pub arena_full: u64,
    /// Engine calls from a hook (`SetAbsBox`, `OnFreeEntPrivateData`) or from outside any call into C.
    pub refused_total: u64,
    pub log_enabled: bool,
    /// Print each log line to stderr as it happens (a crash in C loses the log in memory).
    pub trace: bool,
    pub log: Vec<LogLine>,
    pub depth: u32,
}

impl Default for Report {
    fn default() -> Self {
        Report {
            calls: [0; SLOTS],
            unsupported: [0; SLOTS],
            refused: [0; SLOTS],
            bad_args: [0; SLOTS],
            partial: [0; SLOTS],
            panics: Vec::new(),
            notes: Vec::new(),
            notes_dropped: 0,
            unresolved_strings: 0,
            non_utf8_strings: 0,
            arena_full: 0,
            refused_total: 0,
            log_enabled: false,
            trace: false,
            log: Vec::new(),
            depth: 0,
        }
    }
}

impl Report {
    /// Anything that means the run did not do what C would have: an unsupported slot, a refused call, a bad
    /// argument, a panic, an unreadable string or a full arena. Partial calls are counted apart ([`Report::partial`]).
    pub fn failures(&self) -> u64 {
        let sum = |a: &[u64; SLOTS]| a.iter().sum::<u64>();
        sum(&self.unsupported) + sum(&self.refused) + sum(&self.bad_args) + self.panics.len() as u64 + self.unresolved_strings + self.non_utf8_strings + self.arena_full
    }

    /// Slots called at least once.
    pub fn slots_called(&self) -> usize {
        self.calls.iter().filter(|&&n| n > 0).count()
    }

    /// The coverage table (`docs/game-interface.md`, section 19): every slot that was called or is implemented,
    /// with its calls and failures, and the totals "N of 159".
    pub fn coverage(&self, implemented: &[bool; SLOTS]) -> String {
        let mut s = String::new();
        let n_impl = implemented.iter().filter(|&&b| b).count();
        let _ = writeln!(s, "implemented {n_impl} of {SLOTS}; called {} of {SLOTS}", self.slots_called());
        let _ = writeln!(s, "slot\tname\timplemented\tcalls\tunsupported\tpartial\trefused\tbad_args");
        for i in 0..SLOTS {
            if implemented[i] || self.calls[i] > 0 {
                let _ = writeln!(
                    s,
                    "{i}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    ENGINE_FUNCS[i],
                    if implemented[i] { "yes" } else { "no" },
                    self.calls[i],
                    self.unsupported[i],
                    self.partial[i],
                    self.refused[i],
                    self.bad_args[i]
                );
            }
        }
        s
    }
}

thread_local! {
    static REPORT: RefCell<Report> = RefCell::new(Report::default());
}

fn with<R>(f: impl FnOnce(&mut Report) -> R) -> R {
    REPORT.with_borrow_mut(f)
}

/// A copy of this thread's report.
pub fn snapshot() -> Report {
    REPORT.with_borrow(Report::clone)
}

/// This thread's report, emptied.
pub fn take() -> Report {
    with(core::mem::take)
}

/// Starts or stops the call log (counts are always kept).
pub fn set_log(on: bool) {
    with(|r| r.log_enabled = on);
}

/// Starts or stops printing each log line to stderr as it happens.
pub fn set_trace(on: bool) {
    with(|r| r.trace = on);
}

/// A line straight to stderr when tracing (loading steps outside the call log).
pub(crate) fn trace(msg: &str) {
    if with(|r| r.trace) {
        eprintln!("[gamedll] {msg}");
    }
}

pub(crate) fn call(slot: usize) {
    with(|r| r.calls[slot] += 1);
}

pub(crate) fn unsupported(slot: usize) {
    let first = with(|r| {
        r.unsupported[slot] += 1;
        r.unsupported[slot] == 1
    });
    if first {
        note(format!("unsupported engine function {} (slot {slot}) called", ENGINE_FUNCS[slot]));
    }
}

pub(crate) fn refused(slot: usize) {
    let first = with(|r| {
        r.refused[slot] += 1;
        r.refused_total += 1;
        r.refused[slot] == 1
    });
    if first {
        note(format!("{} (slot {slot}) refused: no engine context (called from a hook or outside any call into C)", ENGINE_FUNCS[slot]));
    }
}

pub(crate) fn bad_arg(slot: usize, what: &str) {
    let first = with(|r| {
        r.bad_args[slot] += 1;
        r.bad_args[slot] == 1
    });
    if first {
        note(format!("{} (slot {slot}): {what}", ENGINE_FUNCS[slot]));
    }
}

pub(crate) fn partial(slot: usize, what: &str) {
    let first = with(|r| {
        r.partial[slot] += 1;
        r.partial[slot] == 1
    });
    if first {
        note(format!("{} (slot {slot}) only partly done: {what}", ENGINE_FUNCS[slot]));
    }
}

pub(crate) fn panicked(slot: &str, msg: String) {
    with(|r| r.panics.push(format!("{slot}: {msg}")));
}

pub(crate) fn unresolved_string(off: i32) {
    let first = with(|r| {
        r.unresolved_strings += 1;
        r.unresolved_strings <= 8
    });
    if first {
        note(format!("string_t {off} names no memory the adapter knows; read as empty"));
    }
}

pub(crate) fn non_utf8_string(off: i32) {
    let first = with(|r| {
        r.non_utf8_strings += 1;
        r.non_utf8_strings <= 8
    });
    if first {
        note(format!("string_t {off} is not UTF-8; read as empty"));
    }
}

pub(crate) fn arena_full(len: usize) {
    let first = with(|r| {
        r.arena_full += 1;
        r.arena_full == 1
    });
    if first {
        note(format!("string arena full: ALLOC_STRING of {len} bytes refused"));
    }
}

pub(crate) fn note(msg: String) {
    with(|r| {
        if r.notes.len() < MAX_NOTES {
            r.notes.push(msg);
        } else {
            r.notes_dropped += 1;
        }
    });
}

/// A call log line at the current depth.
pub(crate) fn log(name: &str, entity: Option<(u16, u32)>, arg: Option<&str>) -> Option<usize> {
    with(|r| {
        if r.trace {
            eprintln!("[gamedll] {}{name} {}", "  ".repeat(r.depth as usize), arg.unwrap_or(""));
        }
        if r.log_enabled {
            let depth = r.depth;
            r.log.push(LogLine { depth, name: name.to_owned(), entity, arg: arg.map(str::to_owned), result: None });
            return Some(r.log.len() - 1);
        }
        None
    })
}

/// Records what a logged call answered (`at`: from [`enter`]).
pub(crate) fn set_result(at: Option<usize>, result: String) {
    if let Some(i) = at {
        with(|r| {
            if let Some(l) = r.log.get_mut(i) {
                l.result = Some(result);
            }
        });
    }
}

/// Logs a call into C and nests what happens during it one level deeper.
pub(crate) fn enter(name: &str, entity: Option<(u16, u32)>, arg: Option<&str>) -> Option<usize> {
    let at = log(name, entity, arg);
    with(|r| r.depth += 1);
    at
}

pub(crate) fn exit() {
    with(|r| r.depth = r.depth.saturating_sub(1));
}
