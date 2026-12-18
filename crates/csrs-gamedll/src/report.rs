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
    /// Further values the C reference log also records (review M3), named as that log names them, flattened: `t` (the
    /// game's time at a top-level call), `a.<key>` for an argument, `r.<key>` for a result, `r.st.<key>` for the
    /// entity state after `Spawn`. Numbers are written as [`num`] writes them, vectors as three numbers separated by
    /// spaces. Read back through the store's `Record` accessors, so they check its field translation against C.
    pub facts: Vec<(&'static str, String)>,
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
    /// `string_t` values that named no readable memory (read as empty: fail closed).
    pub unresolved_strings: u64,
    /// `string_t` values outside every known region, read with the fault-free copy on the real target (section 20.5,
    /// step 2): how often C's `MAKE_STRING` of unknown memory is really needed.
    pub foreign_strings: u64,
    /// Strings that were not UTF-8 (kept losslessly; read lossily only as text).
    pub non_utf8_strings: u64,
    /// `ALLOC_STRING` refused: no arena block could take it (the server stops).
    pub arena_full: u64,
    /// Engine calls made when no context was lent (from outside any call into C, or while poisoned).
    pub refused_total: u64,
    /// Trampoline calls refused because an earlier panic poisoned the adapter (rule 5).
    pub refused_poisoned: u64,
    pub log_enabled: bool,
    /// Print each log line to stderr as it happens (a crash in C loses the log in memory).
    pub trace: bool,
    pub log: Vec<LogLine>,
    pub depth: u32,
    /// `PM_Move` calls whose result was applied.
    pub movement_runs: u64,
    /// Of those, the ones also run through the Rust port ([`crate::Config::compare_movement`]).
    pub movement_compared: u64,
    /// The first differences between the game library's movement and the port's (the field, both values).
    pub movement_differences: Vec<String>,
    /// All differing commands, the first ones listed above.
    pub movement_differing: u64,
    /// Model files `GetModelPtr` read: once per studio model and process (the blocks of `CGame::studio_usage`).
    pub studio_reads: u64,
    /// Bone setups the engine asked of the game's blending interface (hitbox traces, `crate::blend`).
    pub bone_setups: u64,
    /// Times the game's `cvar_t` mirrors were brought in step before a call: only after a variable changed or one
    /// was linked (`prepare`), never once per call.
    pub cvar_syncs: u64,
    /// The `cvar_t`s the game had linked at the last of those.
    pub cvars_linked: usize,
    /// Calls into the game library by name (`dll.AddToFullPack`, ...), logged or not.
    pub game_calls: std::collections::BTreeMap<String, u64>,
    /// `IFileSystem::FileExists` calls through `csrs-fs-stdio` (`crate::fs`), and how many answered true.
    pub fs_file_exists: (u64, u64),
    /// The trace's name filter ([`set_trace_filter`]).
    pub trace_filter: Option<Vec<String>>,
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
            foreign_strings: 0,
            non_utf8_strings: 0,
            arena_full: 0,
            refused_total: 0,
            refused_poisoned: 0,
            log_enabled: false,
            trace: false,
            log: Vec::new(),
            depth: 0,
            movement_runs: 0,
            movement_compared: 0,
            movement_differences: Vec::new(),
            movement_differing: 0,
            studio_reads: 0,
            bone_setups: 0,
            cvar_syncs: 0,
            cvars_linked: 0,
            game_calls: std::collections::BTreeMap::new(),
            fs_file_exists: (0, 0),
            trace_filter: None,
        }
    }
}

impl Report {
    /// Anything that means the run did not do what C would have: an unsupported slot, a refused call, a bad
    /// argument, a panic, an unreadable string or a refused allocation. Partial calls are counted apart
    /// ([`Report::partial`]); text that is not UTF-8 is kept losslessly and is not a failure.
    pub fn failures(&self) -> u64 {
        let sum = |a: &[u64; SLOTS]| a.iter().sum::<u64>();
        sum(&self.unsupported) + sum(&self.refused) + sum(&self.bad_args) + self.panics.len() as u64 + self.unresolved_strings + self.arena_full + self.refused_poisoned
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

/// A bone setup through the game's blending interface.
pub(crate) fn bone_setup() {
    with(|r| r.bone_setups += 1);
}

/// An `IFileSystem::FileExists` answered (`crate::fs`).
pub(crate) fn fs_file_exists(found: bool) {
    with(|r| {
        r.fs_file_exists.0 += 1;
        r.fs_file_exists.1 += u64::from(found);
    });
}

/// A model file read for `GetModelPtr`.
pub(crate) fn studio_read() {
    with(|r| r.studio_reads += 1);
}

/// `prepare` copied the engine's variables into the game's `n` linked `cvar_t`s.
pub(crate) fn cvar_sync(n: usize) {
    with(|r| {
        r.cvar_syncs += 1;
        r.cvars_linked = n;
    });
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

/// Limits the trace to calls whose name contains one of `parts` (`eng.TraceLine`, `dll.Touch`, or just `Trace`), or
/// lifts the limit (`None`). Set at run time from `csrs-server`'s console (S4 PT phase 2).
pub fn set_trace_filter(parts: Option<Vec<String>>) {
    with(|r| r.trace_filter = parts);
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
        note(format!("{} (slot {slot}) refused: no engine context lent (called outside any call into C that lends one)", ENGINE_FUNCS[slot]));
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
        note(format!("string_t {off} is not UTF-8: kept as bytes, shown lossily as text"));
    }
}

pub(crate) fn foreign_string() {
    with(|r| r.foreign_strings += 1);
}

pub(crate) fn arena_refused(len: usize) {
    with(|r| r.arena_full += 1);
    note(format!("string arena: ALLOC_STRING of {len} bytes refused; the server stops"));
}

// ---- poisoning (rule 5, section 20.2; review M2) ----

thread_local! {
    /// Set by the first panic a guard catches, and never cleared while the adapter lives: every later trampoline call
    /// is refused, and the first Rust frame that called into C re-raises it once C has returned.
    static POISONED: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// The first panic's payload, until it is re-raised.
    static PAYLOAD: RefCell<Option<Box<dyn core::any::Any + Send>>> = const { RefCell::new(None) };
}

/// Records a caught panic: the adapter is poisoned from now on.
pub(crate) fn poison(payload: Box<dyn core::any::Any + Send>) {
    POISONED.set(true);
    PAYLOAD.with_borrow_mut(|p| {
        if p.is_none() {
            *p = Some(payload);
        }
    });
}

/// Whether a panic poisoned the adapter.
pub fn is_poisoned() -> bool {
    POISONED.get()
}

/// A trampoline call refused because the adapter is poisoned.
pub(crate) fn refused_poisoned(who: &str) {
    let first = with(|r| {
        r.refused_poisoned += 1;
        r.refused_poisoned == 1
    });
    if first {
        note(format!("{who} refused: the adapter is poisoned by an earlier panic"));
    }
}

/// Re-raises the poisoning panic, in a Rust frame after a call into C returned. Once it was re-raised, the adapter
/// stays poisoned and a later call re-raises a plain panic.
pub(crate) fn reraise_if_poisoned() {
    if !POISONED.get() {
        return;
    }
    match PAYLOAD.with_borrow_mut(Option::take) {
        Some(p) => std::panic::resume_unwind(p),
        None => panic!("the game library adapter is poisoned by an earlier panic"),
    }
}

/// Clears the poisoned state (a new adapter is installed).
pub(crate) fn clear_poison() {
    POISONED.set(false);
    PAYLOAD.with_borrow_mut(|p| *p = None);
}

/// One applied `PM_Move`: `compared` is `None` without the comparison, else the differences found (none: equal).
pub(crate) fn movement(compared: Option<Vec<String>>) {
    with(|r| {
        r.movement_runs += 1;
        if let Some(d) = compared {
            r.movement_compared += 1;
            if !d.is_empty() {
                r.movement_differing += 1;
                for x in d {
                    if r.movement_differences.len() < MAX_NOTES {
                        r.movement_differences.push(x);
                    }
                }
            }
        }
    });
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
        if r.trace && r.trace_filter.as_ref().map_or(true, |f| f.iter().any(|p| name.contains(p.as_str()))) {
            let ent = entity.map_or(String::new(), |(i, _)| format!(" e{i}"));
            eprintln!("[gamedll] {}{name}{ent} {}", "  ".repeat(r.depth as usize), arg.unwrap_or(""));
        }
        if r.log_enabled {
            let depth = r.depth;
            r.log.push(LogLine { depth, name: name.to_owned(), entity, arg: arg.map(str::to_owned), result: None, facts: Vec::new() });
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
    with(|r| {
        r.depth += 1;
        match r.game_calls.get_mut(name) {
            Some(n) => *n += 1,
            None => {
                r.game_calls.insert(name.to_owned(), 1);
            }
        }
    });
    OPEN.with_borrow_mut(|o| o.push(at));
    at
}

/// The game's time on a call logged at depth 0 (the spy writes `t` on top-level records only): taken from the lent
/// context, if one is published.
pub(crate) fn top_time(at: Option<usize>) {
    if let Some(t) = crate::active::try_cx(|cx| cx.time()) {
        top_time_is(at, t);
    }
}

/// [`top_time`] with the time given (a legacy hook holds its context itself).
pub(crate) fn top_time_is(at: Option<usize>, t: f64) {
    if at.is_some() && with(|r| r.depth) == 1 {
        set_fact(at, "t", num(t as f32));
    }
}

pub(crate) fn exit() {
    with(|r| r.depth = r.depth.saturating_sub(1));
    let at = OPEN.with_borrow_mut(Vec::pop).flatten();
    LAST.set(at);
}

thread_local! {
    /// The log entries of the calls in progress, innermost last (`None` for a call not logged).
    static OPEN: RefCell<Vec<Option<usize>>> = const { RefCell::new(Vec::new()) };
    /// The entry of the call that exited last.
    static LAST: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
}

/// Whether calls are logged (facts are worth computing).
pub(crate) fn logging() -> bool {
    with(|r| r.log_enabled)
}

/// A fact (review M3) on the innermost call in progress.
pub(crate) fn fact(key: &'static str, value: String) {
    let at = OPEN.with_borrow(|o| o.last().copied().flatten());
    set_fact(at, key, value);
}

/// A fact on the entry `at`.
pub(crate) fn set_fact(at: Option<usize>, key: &'static str, value: String) {
    if let Some(i) = at {
        with(|r| {
            if let Some(l) = r.log.get_mut(i) {
                l.facts.push((key, value));
            }
        });
    }
}

/// The entry of the innermost call in progress.
pub(crate) fn open_entry() -> Option<usize> {
    OPEN.with_borrow(|o| o.last().copied().flatten())
}

/// The entry of the call that exited last (for facts known only after the call into C returned).
pub(crate) fn last_exited() -> Option<usize> {
    LAST.get()
}

/// A number as the facts write it: the shortest form of the `f32`.
pub fn num(v: f32) -> String {
    format!("{v}")
}

/// A vector as the facts write it: three numbers separated by spaces.
pub fn vec3(v: [f32; 3]) -> String {
    format!("{} {} {}", v[0], v[1], v[2])
}

/// The entity state facts the reference log records with `prefix` (`r.st.` after `Spawn`, `r.` after a placement
/// function): only the keys in `keys`.
pub(crate) fn state_facts<C: csrs_game::Context + ?Sized>(at: Option<usize>, prefix: &'static str, cx: &C, e: csrs_game::EntityId, keys: &[&'static str]) {
    use csrs_game::Record;
    if at.is_none() {
        return;
    }
    let Some(r) = cx.ent(e) else { return };
    for &k in keys {
        let v = match k {
            "model" => cx.string(r.model()).into_owned(),
            "mi" => i32::from(r.modelindex().0).to_string(),
            "org" => vec3(r.origin()),
            "ang" => vec3(r.angles()),
            "mins" => vec3(r.mins()),
            "maxs" => vec3(r.maxs()),
            "size" => vec3(r.size()),
            "absmin" => vec3(r.absmin()),
            "absmax" => vec3(r.absmax()),
            "vel" => vec3(r.velocity()),
            "solid" => r.solid().0.to_string(),
            "mt" => r.movetype().0.to_string(),
            "flags" => r.flags().0.to_string(),
            "eff" => r.effects().to_string(),
            "nt" => num(r.nextthink()),
            "sf" => r.spawnflags().to_string(),
            // Only when set, as the spy writes them (S4 task 6c).
            "tn" if r.targetname() != csrs_game::StrId::EMPTY => cx.string(r.targetname()).into_owned(),
            "tg" if r.target() != csrs_game::StrId::EMPTY => cx.string(r.target()).into_owned(),
            _ => continue,
        };
        // Keys are static: leak-free concatenation through a fixed table.
        set_fact(at, fact_key(prefix, k), v);
    }
}

/// `prefix` + `key` as a static string, for the fixed set of state keys.
fn fact_key(prefix: &'static str, key: &'static str) -> &'static str {
    macro_rules! keys {
        ($($k:literal),*) => {
            match (prefix, key) {
                $( ("r.st.", $k) => concat!("r.st.", $k), ("r.", $k) => concat!("r.", $k), )*
                _ => "?",
            }
        };
    }
    keys!("model", "mi", "org", "ang", "mins", "maxs", "size", "absmin", "absmax", "vel", "solid", "mt", "flags", "eff", "nt", "sf", "tn", "tg")
}

/// The keys of `st` after `Spawn`.
pub(crate) const SPAWN_STATE: [&str; 16] = ["model", "mi", "org", "ang", "mins", "maxs", "absmin", "absmax", "solid", "mt", "flags", "eff", "nt", "sf", "tn", "tg"];

/// Writes this thread's whole slot table to `$CSRS_COVERAGE_DIR/<name><tag>.tsv` when dropped, if that variable is set
/// (`<tag>` is `$CSRS_COVERAGE_TAG`, empty by default: a test run on several inputs keeps one table per input):
/// one row per engine slot (number, name, status, calls, unsupported, partial, refused, bad arguments), the status
/// being `implemented`, `stub` (an out-parameter stub, fail-stop) or `missing` (fail-stop). An integration test holds
/// one for its whole run, so a failing test writes its table too; `scripts/coverage.py` merges the suite's tables
/// into `docs/s4-coverage.md` (S4 task 8).
pub struct CoverageOnDrop(pub &'static str);

impl Drop for CoverageOnDrop {
    fn drop(&mut self) {
        let Some(dir) = std::env::var_os("CSRS_COVERAGE_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let r = snapshot();
        let implemented = crate::engfuncs::implemented();
        let present = crate::engfuncs::build().1;
        let mut s = String::from("slot\tname\tstatus\tcalls\tunsupported\tpartial\trefused\tbad_args\n");
        for i in 0..SLOTS {
            let status = if implemented[i] { "implemented" } else if present[i] { "stub" } else { "missing" };
            let _ = writeln!(s, "{i}\t{}\t{status}\t{}\t{}\t{}\t{}\t{}", ENGINE_FUNCS[i], r.calls[i], r.unsupported[i], r.partial[i], r.refused[i], r.bad_args[i]);
        }
        let _ = std::fs::create_dir_all(&dir);
        let tag = std::env::var("CSRS_COVERAGE_TAG").unwrap_or_default();
        if let Err(e) = std::fs::write(dir.join(format!("{}{tag}.tsv", self.0)), s) {
            eprintln!("coverage: {}: {e}", self.0);
        }
    }
}

/// How many of the 159 engine slots the adapter implements (the coverage table's count).
pub fn implemented_slots() -> usize {
    crate::engfuncs::implemented().iter().filter(|&&b| b).count()
}

/// Test-only fault injection (feature `testkit`, enabled only by this crate's own tests): makes a trampoline panic
/// inside its guard, to check panic containment on a real nested path.
#[cfg(feature = "testkit")]
pub mod testkit {
    use std::cell::Cell;

    thread_local! {
        static PANIC_AT: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// The next call of engine slot `slot` on this thread panics inside its guard (once).
    pub fn panic_at_next(slot: usize) {
        PANIC_AT.set(Some(slot));
    }

    pub(crate) fn fire(slot: usize) {
        if PANIC_AT.get() == Some(slot) {
            PANIC_AT.set(None);
            panic!("injected panic in engine slot {slot}");
        }
    }
}

/// Without `testkit`: nothing.
#[cfg(not(feature = "testkit"))]
pub(crate) mod testkit {
    #[inline(always)]
    pub(crate) fn fire(_slot: usize) {}
}

/// A real-library test that ends without running because an input is missing (S4-R A4, review M12): says so on
/// stderr and appends `test<TAB>why` to `$CSRS_SKIP_LOG` when set, so `scripts/test-all.sh` counts it as skipped rather
/// than passed. Callers assert first that `CSRS_REQUIRE_INPUTS` is not set.
pub fn skipped(test: &str, why: &str) {
    eprintln!("{test}: {why}: skipped");
    if let Some(path) = std::env::var_os("CSRS_SKIP_LOG") {
        use std::io::Write;
        // One write per line, so tests skipping at once on other threads do not interleave (O_APPEND).
        let line = format!("{test}\t{why}\n");
        let f = std::fs::OpenOptions::new().create(true).append(true).open(path);
        assert!(f.and_then(|mut f| f.write_all(line.as_bytes())).is_ok(), "CSRS_SKIP_LOG could not be written");
    }
}

