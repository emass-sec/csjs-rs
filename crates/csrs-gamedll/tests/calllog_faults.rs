// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R4 (review H5): injected faults in the call-log comparison (`calllog::compare`). One fault per compared key
//! type (the edict, argument and answer columns; `a.`, `r.`, `r.tr.`, `r.st.` and time facts; number, vector, string and
//! null values), each value wrong and each
//! missing on our side, plus the review's own cases: `TraceHull` and `TraceTexture` points, `SetPhysicsKeyValue` and
//! `SetKeyValue` values, `ModelIndex` names, and a log with every edict, argument and answer missing. The control
//! (identical logs, a covered key compared through its column, a justified key) must pass.

mod calllog;

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use calllog::{compare, Call};

fn call(name: &str, entity: Option<&str>, arg: Option<&str>, result: Option<&str>, facts: &[(&str, &str)]) -> Call {
    Call {
        depth: 0,
        name: name.into(),
        entity: entity.map(Into::into),
        arg: arg.map(Into::into),
        result: result.map(Into::into),
        facts: facts.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect::<BTreeMap<_, _>>(),
    }
}

/// A reference sequence covering every column and fact type.
fn reference() -> Vec<Call> {
    vec![
        call("dll.KeyValue", Some("1.1"), Some("origin=0 0 0"), None, &[("a.key", "origin"), ("a.val", "0 0 0"), ("t", "1")]),
        call("eng.PrecacheModel", None, Some("models/p.mdl"), Some("3"), &[("a.name", "models/p.mdl"), ("r.r", "3")]),
        call("eng.TraceHull", Some("1.1"), None, None, &[("a.s", "0 0 0"), ("a.e", "0 0 64"), ("a.hull", "1"), ("a.skip", "null"), ("r.fraction", "1"), ("r.tr.fr", "1"), ("r.tr.end", "0 0 64"), ("r.st.solid", "0")]),
        call("eng.TraceTexture", None, None, Some("aaa"), &[("a.s", "1 2 3"), ("a.e", "4 5 6")]),
        call("eng.SetPhysicsKeyValue", Some("2.1"), Some("slj"), None, &[("a.key", "slj"), ("a.val", "1")]),
        call("eng.SetKeyValue", None, Some("model"), None, &[("a.key", "model"), ("a.val", "player")]),
        call("eng.ModelIndex", None, Some("sprites/x.spr"), Some("7"), &[("a.name", "sprites/x.spr"), ("r.r", "7")]),
        call("eng.LoadFileForMe", None, Some("a.txt"), Some("5"), &[("a.name", "a.txt"), ("r.len", "5"), ("r.sha256", "ab")]),
    ]
}

/// What our adapter logs for the same calls: the columns, and the facts it records itself.
fn ours() -> Vec<Call> {
    let mut v = reference();
    // The adapter writes KeyValue as its argument, not as facts: covered through the compared argument column.
    v[0].facts.remove("a.key");
    v[0].facts.remove("a.val");
    // The precache's name and answer travel in the columns.
    v[1].facts.remove("a.name");
    v[1].facts.remove("r.r");
    // SetPhysicsKeyValue's key is its argument.
    v[4].facts.remove("a.key");
    // The file's hash is a justified gap (`calllog::JUSTIFIED`).
    v[7].facts.remove("r.sha256");
    v
}

fn passes(want: &[Call], got: &[Call]) -> bool {
    let out = std::env::temp_dir().join(format!("csrs-calllog-faults-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&out).unwrap();
    let ok = catch_unwind(AssertUnwindSafe(|| compare(want, got, &out, "", "faults"))).is_ok();
    let _ = std::fs::remove_dir_all(&out);
    ok
}

/// `f` injects one fault into our log; the comparison must fail.
fn caught(what: &str, f: impl FnOnce(&mut Vec<Call>)) {
    let mut got = ours();
    f(&mut got);
    assert!(!passes(&reference(), &got), "fault not caught: {what}");
}

#[test]
fn the_control_passes() {
    assert!(passes(&reference(), &ours()));
}

#[test]
fn a_wrong_column_value_is_caught() {
    caught("edict", |g| g[0].entity = Some("1.2".into()));
    caught("argument", |g| g[1].arg = Some("models/q.mdl".into()));
    caught("answer", |g| g[1].result = Some("4".into()));
}

#[test]
fn a_column_only_the_reference_records_is_caught() {
    caught("edict missing", |g| g[0].entity = None);
    caught("argument missing", |g| g[5].arg = None);
    caught("answer missing", |g| g[3].result = None);
    caught("every edict, argument and answer missing", |g| {
        for c in g.iter_mut() {
            (c.entity, c.arg, c.result) = (None, None, None);
        }
    });
}

#[test]
fn a_wrong_fact_of_each_type_is_caught() {
    caught("a. fact", |g| *g[2].facts.get_mut("a.hull").unwrap() = "2".into());
    caught("r. fact", |g| *g[2].facts.get_mut("r.fraction").unwrap() = "0.5".into());
    caught("r.tr. fact (a trace's nested result)", |g| *g[2].facts.get_mut("r.tr.fr").unwrap() = "0.5".into());
    caught("r.tr. vector", |g| *g[2].facts.get_mut("r.tr.end").unwrap() = "0 0 63".into());
    caught("r.st. fact", |g| *g[2].facts.get_mut("r.st.solid").unwrap() = "4".into());
    caught("a null fact given a value", |g| *g[2].facts.get_mut("a.skip").unwrap() = "1.1:player".into());
    caught("time", |g| *g[0].facts.get_mut("t").unwrap() = "2".into());
}

#[test]
fn a_fact_only_the_reference_records_is_caught_unless_justified() {
    caught("a. fact missing", |g| {
        g[2].facts.remove("a.hull");
    });
    caught("r. fact missing", |g| {
        g[2].facts.remove("r.fraction");
    });
    caught("r.tr. fact missing", |g| {
        g[2].facts.remove("r.tr.fr");
    });
    caught("a null fact missing", |g| {
        g[2].facts.remove("a.skip");
    });
    caught("r.st. fact missing", |g| {
        g[2].facts.remove("r.st.solid");
    });
    caught("time missing", |g| {
        g[0].facts.remove("t");
    });
    // A covered key counts only when its column was compared.
    caught("covered argument key, argument column missing", |g| g[0].arg = None);
}

/// The review's blind spots (H5): each wrong value, then each value missing on our side.
#[test]
fn the_reviews_cases_are_caught() {
    caught("TraceHull start", |g| *g[2].facts.get_mut("a.s").unwrap() = "0 0 1".into());
    caught("TraceHull end", |g| *g[2].facts.get_mut("a.e").unwrap() = "0 0 65".into());
    caught("TraceTexture start", |g| *g[3].facts.get_mut("a.s").unwrap() = "1 2 4".into());
    caught("TraceTexture end", |g| *g[3].facts.get_mut("a.e").unwrap() = "4 5 7".into());
    caught("SetPhysicsKeyValue key", |g| g[4].arg = Some("pmodel".into()));
    caught("SetPhysicsKeyValue value", |g| *g[4].facts.get_mut("a.val").unwrap() = "0".into());
    caught("SetKeyValue value", |g| *g[5].facts.get_mut("a.val").unwrap() = "vip".into());
    caught("ModelIndex name", |g| g[6].arg = Some("sprites/y.spr".into()));
    caught("TraceHull end missing", |g| {
        g[2].facts.remove("a.e");
    });
    caught("SetPhysicsKeyValue key missing", |g| g[4].arg = None);
    caught("SetPhysicsKeyValue value missing", |g| {
        g[4].facts.remove("a.val");
    });
    caught("SetKeyValue value missing", |g| {
        g[5].facts.remove("a.val");
    });
    caught("ModelIndex name missing", |g| g[6].arg = None);
}

#[test]
fn a_different_sequence_is_caught() {
    caught("a call missing", |g| {
        g.remove(3);
    });
    caught("a call renamed", |g| g[3].name = "eng.TraceLine".into());
    caught("a call at another depth", |g| g[3].depth = 1);
}

/// S4-R R10 (review M6): a recording that is not pinned, as one cut short or changed would be, is not read.
#[test]
fn an_unpinned_or_truncated_recording_is_refused() {
    let dir = std::env::temp_dir().join(format!("csrs-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("calllog.jsonl");
    std::fs::write(&f, "{\"k\":\"call\",\"fn\":\"eng.Time\"}\n{\"k\":\"ca").unwrap();
    let err = std::panic::catch_unwind(|| calllog::read_pinned(&f).1.path).expect_err("an unpinned file is refused");
    let msg = err.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(msg.contains("is not a pinned recording") && msg.contains("sha256"), "{msg}");
    std::fs::remove_dir_all(&dir).unwrap();
}
