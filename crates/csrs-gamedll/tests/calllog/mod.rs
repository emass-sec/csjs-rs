// SPDX-License-Identifier: GPL-3.0-or-later
//! The call-log comparison shared by M1 (`map_load.rs`) and the level-change test (`level_changes.rs`): the reference
//! log (`csrs-spy`'s `calllog.jsonl`, `docs/calllog-format.md`) and the adapter's log turned into the same call
//! records, then compared call for call, field by field and fact by fact.
#![allow(dead_code)]

use std::fmt::Write as _;
use std::path::Path;

use csrs_gamedll::report;

/// One call of a log: depth, name (`dll.KeyValue`, `eng.PrecacheModel`, …), and what both logs can record about it:
/// the edict as `index.serial`, the main argument and the answer, written the same way on both sides; and the further
/// values (facts, review M3), flattened as `t`, `a.<key>`, `r.<key>`, `r.st.<key>`.
#[derive(Clone, Debug, Default)]
pub struct Call {
    pub depth: u32,
    pub name: String,
    pub entity: Option<String>,
    pub arg: Option<String>,
    pub result: Option<String>,
    pub facts: std::collections::BTreeMap<String, String>,
}

/// The argument keys the columns above already cover, not repeated as facts.
/// Reference facts compared through a call's main argument or answer ([`c_arg`], [`c_result`] read exactly these
/// keys), so not counted as recorded only by the reference.
pub const MAIN_FIELDS: &[(&str, &str)] = &[
    ("eng.NumberOfEntities", "r.r"),
    ("eng.PrecacheModel", "r.r"),
    ("eng.PrecacheSound", "r.r"),
    ("eng.PrecacheGeneric", "r.r"),
    ("eng.PrecacheEvent", "r.r"),
    ("eng.RegUserMsg", "r.r"),
    ("eng.DecalIndex", "r.r"),
    ("eng.CheckParm", "r.r"),
    ("eng.CVarGetFloat", "r.r"),
    ("eng.CVarGetPointer", "r.value"),
    ("eng.CreateNamedEntity", "r.r"),
    ("eng.LoadFileForMe", "r.len"),
    ("eng.LightStyle", "a.style"),
    ("eng.MessageBegin", "a.dest"),
    ("eng.MessageBegin", "a.type"),
    ("eng.PvAllocEntPrivateData", "a.size"),
    ("eng.ModelFrames", "a.mi"),
    ("eng.ModelFrames", "r.r"),
    ("eng.FindEntityByString", "a.field"),
    ("eng.FindEntityByString", "a.value"),
    ("eng.FindEntityByString", "r.r"),
    ("eng.FindClientInPVS", "r.r"),
    ("eng.TraceLine", "a.nm"),
    ("eng.FindEntityInSphere", "a.rad"),
    ("eng.FindEntityInSphere", "r.r"),
    ("eng.PointContents", "a.p"),
    ("eng.PointContents", "r.r"),
    // S4 task 9 (players and bots).
    ("eng.CVarGetString", "r.r"),
    ("eng.MessageEnd", "a.args"),
    ("eng.EmitSound", "a.sample"),
    ("eng.CanSkipPlayer", "r.r"),
    ("eng.GetPlayerUserId", "r.r"),
    ("eng.SetClientMaxspeed", "a.v"),
];

/// Reference facts left uncompared on purpose (S4 task 6c, the 66 categories), each with its reason. [`compare`]
/// fails on any other key recorded only by the reference, so a new gap cannot pass unnoticed.
pub const JUSTIFIED: &[(&str, &str, &str)] = &[
    ("dll.PM_Init", "r.v2_seq", "the spy's own movement-stream counter, not game state"),
    ("dll.PM_Move", "r.v2_seq", "the spy's own movement-stream counter, not game state"),
    ("eng.StaticDecal", "a.untyped", "the spy logs the slot untyped in the v1 recordings: there is no reference value; the adapter's typed record has no counterpart"),
    ("eng.CreateFakeClient", "a.untyped", "logged untyped by the spy (S4 task 9): a name only; zbot_ref.rs lowers the adapter's typed record to that form"),
    ("eng.RunPlayerMove", "a.untyped", "logged untyped by the spy (S4 task 9): the command's seed is compared through the CmdStart that follows"),
    ("eng.GetFileSize", "a.untyped", "logged untyped by the spy (S4 task 9): a name only"),
    ("eng.GetApproxWavePlayLen", "a.untyped", "logged untyped by the spy (S4 task 9): a name only; the lengths reach the game's chatter timing, which the following calls show"),
    ("eng.CVarGetPointer", "r.r", "the null answer for an unknown name, compared as the call's answer (null)"),
    ("eng.LoadFileForMe", "r.r", "a pointer, or null for a missing file; compared through the answer (the length, or null)"),
    ("eng.LoadFileForMe", "r.sha256", "the file's hash: both sides read the same game data; the length is compared as the answer"),
    ("eng.MessageBegin", "a.name", "the spy's own label for the type number (`csrs-spy/src/record.rs` `name_of`: the name it saw registered, else `svc_N`): determined by the type, compared in the argument, and the `RegUserMsg` answers, compared at registration"),
    ("eng.MessageEnd", "a.name", "the spy's own label for the open message's type, as for `MessageBegin`: the type is compared at the `MessageBegin` that opened it"),
    ("dll.Spawn", "r.st.*", "entities the game removes inside its own Spawn (lights): C's spy reads the freed edict, our store keeps no record for a freed slot (M1: 12 of 55 Spawns remove their entity, the 12 without our state)"),
];

/// A reference fact as compared: the value, except for the engine's own bookkeeping bits in a cvar's flags, which
/// Xash sets on its cvars and our engine does not keep: `FCVAR_CHANGED` (set at each change), `FCVAR_EXTENDED` (the
/// extended structure) and `FCVAR_ALLOCATED` (engine-allocated) (`common/cvardef.h:65`, `:72`, `:73`). ReGameDLL never
/// reads them; every other bit is compared.
pub fn normalized(name: &str, key: &str, v: &str) -> String {
    const ENGINE_BOOKKEEPING: u64 = (1 << 13) | (1 << 18) | (1 << 19);
    match (name, key, v.parse::<u64>()) {
        ("eng.CVarGetPointer", "r.flags", Ok(f)) => (f & !ENGINE_BOOKKEEPING).to_string(),
        _ => v.to_owned(),
    }
}

fn justified(name: &str, key: &str) -> bool {
    JUSTIFIED.iter().any(|&(f, k, _)| f == name && (k == key || k.strip_suffix('*').is_some_and(|p| key.starts_with(p))))
}

/// The column (0 the edict, 1 the main argument, 2 the answer) a reference fact of `name` is part of, if any (S4-R R4,
/// review H5): a key the main argument is built from (`main_arg_keys`, the same branches as `c_arg`), else `a.e` as the
/// edict (a trace's `a.e` is its end point, which is part of the argument only where `c_arg` builds it in), else an
/// answer field of `MAIN_FIELDS`. Such a fact counts as compared only on a call where that column was compared on both
/// sides (and so found equal), and `a.e` only where it equals the edict column; otherwise it is a fact like any other:
/// compared when both record it, or recorded only by the reference.
fn part_of_column(name: &str, key: &str) -> Option<usize> {
    if main_arg_keys(name).contains(&key) {
        Some(1)
    } else if key == "a.e" {
        Some(0)
    } else if MAIN_FIELDS.contains(&(name, key)) {
        Some(2)
    } else {
        None
    }
}

/// A reference value written as the adapter writes facts: numbers in the shortest `f32` form (integers as
/// integers), vectors as numbers separated by spaces, strings as they are. Arrays of anything else are not facts.
pub fn fact_text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Number(_) => Some(num(v)),
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Null => Some("null".into()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Array(a) if a.iter().all(|x| x.is_number()) => Some(a.iter().map(num).collect::<Vec<_>>().join(" ")),
        _ => None,
    }
}

/// `prefix.<key>` for every key of the object `v`, objects flattened.
pub fn flatten(prefix: &str, v: &serde_json::Value, out: &mut std::collections::BTreeMap<String, String>) {
    let Some(o) = v.as_object() else { return };
    for (k, x) in o {
        let key = format!("{prefix}.{k}");
        if x.is_object() {
            flatten(&key, x, out);
        } else if let Some(t) = fact_text(x) {
            out.insert(key, t);
        }
    }
}

/// A number as `csrs-gamedll` logs it: the shortest form of the `f32`.
pub fn num(v: &serde_json::Value) -> String {
    match v.as_i64() {
        Some(i) if v.is_i64() || v.is_u64() => i.to_string(),
        _ => format!("{}", v.as_f64().unwrap_or(f64::NAN) as f32),
    }
}

pub fn s(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// The edict of a reference record: `index.serial:classname` → `index.serial`.
pub fn edict(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(|e| e.split(':').next().unwrap_or(e).to_owned())
}

/// The main argument, written as `csrs-gamedll` logs it.
pub fn c_arg(name: &str, a: &serde_json::Value) -> Option<String> {
    Some(match name {
        "dll.KeyValue" => format!("{}={}", a["key"].as_str()?, a["val"].as_str()?),
        "eng.AllocString" | "eng.ServerPrint" | "eng.ServerCommand" => s(&a["s"])?,
        "eng.CreateNamedEntity" => s(&a["cls"])?,
        "eng.SetModel" => s(&a["m"])?,
        "eng.AlertMessage" => s(&a["text"])?,
        "eng.LightStyle" => format!("{} {}", num(&a["style"]), a["val"].as_str()?),
        "eng.MessageBegin" => format!("{} {}", num(&a["dest"]), num(&a["type"])),
        "eng.MessageEnd" => a["args"]
            .as_array()?
            .iter()
            .map(|p| {
                let v = &p[1];
                format!("{}:{}", p[0].as_str().unwrap_or("?"), v.as_str().map_or_else(|| num(v), str::to_owned))
            })
            .collect::<Vec<_>>()
            .join(" "),
        "eng.RandomLong" | "eng.RandomFloat" => format!("{} {}", num(&a["lo"]), num(&a["hi"])),
        "eng.PvAllocEntPrivateData" => num(&a["size"]),
        "eng.SetKeyValue" => s(&a["key"])?,
        // S4 task 6c.
        "eng.TraceLine" => format!("{} {} {}", fact_text(&a["s"])?, fact_text(&a["e"])?, num(&a["nm"])),
        "eng.ModelFrames" => num(&a["mi"]),
        "eng.FindEntityByString" => format!("{} {}", fact_text(&a["field"])?, fact_text(&a["value"])?),
        // S4 task 9 (zBot).
        "eng.FindEntityInSphere" => num(&a["rad"]),
        "eng.PointContents" => fact_text(&a["p"])?,
        "eng.EmitSound" => s(&a["sample"])?,
        "eng.InfoKeyValue" | "eng.SetClientKeyValue" | "eng.SetPhysicsKeyValue" => s(&a["key"])?,
        "eng.SetClientMaxspeed" => num(&a["v"]),
        _ => s(&a["name"])?,
    })
}

/// The argument keys [`c_arg`] reads for `name`, per function (S4-R R4: kept beside it, branch for branch).
pub fn main_arg_keys(name: &str) -> &'static [&'static str] {
    match name {
        "dll.KeyValue" => &["a.key", "a.val"],
        "eng.AllocString" | "eng.ServerPrint" | "eng.ServerCommand" => &["a.s"],
        "eng.CreateNamedEntity" => &["a.cls"],
        "eng.SetModel" => &["a.m"],
        "eng.AlertMessage" => &["a.text"],
        "eng.LightStyle" => &["a.style", "a.val"],
        "eng.MessageBegin" => &["a.dest", "a.type"],
        "eng.MessageEnd" => &["a.args"],
        "eng.RandomLong" | "eng.RandomFloat" => &["a.lo", "a.hi"],
        "eng.PvAllocEntPrivateData" => &["a.size"],
        "eng.SetKeyValue" => &["a.key"],
        "eng.TraceLine" => &["a.s", "a.e", "a.nm"],
        "eng.ModelFrames" => &["a.mi"],
        "eng.FindEntityByString" => &["a.field", "a.value"],
        "eng.FindEntityInSphere" => &["a.rad"],
        "eng.PointContents" => &["a.p"],
        "eng.EmitSound" => &["a.sample"],
        "eng.InfoKeyValue" | "eng.SetClientKeyValue" | "eng.SetPhysicsKeyValue" => &["a.key"],
        "eng.SetClientMaxspeed" => &["a.v"],
        _ => &["a.name"],
    }
}

/// The answer, written as `csrs-gamedll` logs it, for the calls whose answer it records.
pub fn c_result(name: &str, r: &serde_json::Value) -> Option<String> {
    Some(match name {
        "eng.PrecacheModel" | "eng.PrecacheSound" | "eng.PrecacheGeneric" | "eng.PrecacheEvent" | "eng.RegUserMsg" | "eng.DecalIndex" | "eng.CheckParm" | "eng.CVarGetFloat" => num(&r["r"]),
        "eng.CVarGetString" => s(&r["r"])?,
        "eng.CVarGetPointer" => if r["value"].is_null() { "null".into() } else { num(&r["value"]) },
        "eng.CreateNamedEntity" => edict(&r["r"]).unwrap_or_else(|| "null".into()),
        "eng.LoadFileForMe" => if r["len"].is_null() { "null".into() } else { num(&r["len"]) },
        // S4 task 6c.
        "eng.ModelFrames" => num(&r["r"]),
        "eng.FindEntityByString" | "eng.FindClientInPVS" | "eng.FindEntityInSphere" => s(&r["r"])?,
        "eng.PointContents" | "eng.CanSkipPlayer" | "eng.GetPlayerUserId" => num(&r["r"]),
        // S4-R R2.
        "eng.NumberOfEntities" => num(&r["r"]),
        _ => return None,
    })
}

/// The engine seed that reproduces a reference session's random draws: C seeds its generator from the clock on the
/// first draw (`COM_SetRandomSeed(0)`: `idum = -time(NULL)`, `common/common.c:109-118`), so the seed is minus the
/// Unix time `seed.txt` next to the log holds, as `rng_oracle` (`crates/csrs-spy/examples/rng_oracle.rs`) recovered
/// it from the log's own draws. `None` without that file.
pub fn reference_seed(log: &Path) -> Option<i32> {
    let seed = log.with_file_name("seed.txt");
    let t = if seed.exists() { read_pinned(&seed).0 } else { return None };
    let t: i64 = t.trim().parse().ok()?;
    Some((t as i32).wrapping_neg())
}

/// A recording file's pin (S4-R R10, review M6): its row in `refs/recordings.tsv` (`scripts/pin-recordings.sh`), with
/// the C engine and game library that made it, as SHA-256 (or "unrecorded").
pub struct Pin {
    pub path: String,
    pub engine: String,
    pub library: String,
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// A recording file's text, read only if it is pinned: found in `refs/recordings.tsv` by its SHA-256 and size, so
/// whatever path it is mounted at; with its pin. A file that is not a pinned recording (changed, truncated, or never
/// pinned) stops the test.
pub fn read_pinned(file: &Path) -> (String, Pin) {
    let bytes = std::fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let sum = sha256_hex(&bytes);
    let pins = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../refs/recordings.tsv")).expect("refs/recordings.tsv");
    let row: Vec<&str> = pins
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|f| f.len() == 5 && f[2] == sum && f[1] == bytes.len().to_string())
        .unwrap_or_else(|| {
            panic!("{} ({} bytes, sha256 {sum}) is not a pinned recording (refs/recordings.tsv, scripts/pin-recordings.sh)", file.display(), bytes.len())
        });
    let text = String::from_utf8(bytes).unwrap_or_else(|_| panic!("{}: not UTF-8", file.display()));
    (text, Pin { path: row[0].to_owned(), engine: row[3].to_owned(), library: row[4].to_owned() })
}

/// The game library a test loads is the one that made its recording (review M6: the references came from the x87
/// library, live sessions use the SSE2 one; a comparison against the other build proves nothing about either).
pub fn assert_recorded_with(pin: &Pin, library: &Path) {
    let lib = sha256_hex(&std::fs::read(library).unwrap_or_else(|e| panic!("{}: {e}", library.display())));
    assert_eq!(lib, pin.library, "{} was recorded with game library {}, but this test loads {} (sha256 {lib})", pin.path, pin.library, library.display());
}

/// One map load of a reference log: the map, the game's time at the `ServerDeactivate` that began it (`None` for
/// the first), and its calls.
pub struct Load {
    pub map: String,
    pub deactivate_t: Option<f32>,
    pub calls: Vec<Call>,
    /// The frames the map then ran, up to the next level change (none after the last load): each frame record's
    /// game time and frame length (`globals->time`, `globals->frametime`, written as the frame's `StartFrame` begins).
    pub frames: Vec<(f32, f32)>,
    /// The calls of those frames, from the first `StartFrame` after the baselines to the last call before the next
    /// level change's `ServerDeactivate`.
    pub frame_calls: Vec<Call>,
}

/// The reference sequence of the first map load (M1): every `call` and `enter` record through `ServerActivate` and
/// the settle frames, up to the first `CreateBaseline`, an `enter`'s answer and result facts taken from its `exit`.
/// Known difference, allowed and named: the reference calls `ResetGlobalState` twice in a row before the map, because
/// Xash's `map` command shuts the game down once itself and its frame loop's shutdown state does it again
/// (independent review 8.1: `host_state.c:88`, `:169-170`, `:222-223`; `sv_init.c:761-764`); ReGameDLL's function is
/// idempotent (`dlls/saverestore.cpp:1101-1107`); the adapter calls it once, so repeats are folded.
pub fn reference(path: &Path) -> Vec<Call> {
    reference_loads(path).into_iter().next().map(|l| l.calls).unwrap_or_default()
}

/// Every map load of a reference log (S4 task 6c): the first from the start of the log, each later one from the
/// depth-0 `ServerDeactivate` of a level change, each up to its `CreateBaseline` (the engine's own baselines here).
/// The frames a map runs between its load and the next level change are kept apart, in [`Load::frames`] and
/// [`Load::frame_calls`]. A load with no `CreateBaseline` (the session's final shutdown) is left out.
pub fn reference_loads(path: &Path) -> Vec<Load> {
    loads(path, false)
}

/// As [`reference_loads`], keeping the frames after the last load up to the session's final `ServerDeactivate` (S4
/// task 9: a session of one map, ended by the operator's `quit`).
pub fn reference_session(path: &Path) -> Vec<Load> {
    loads(path, true)
}

/// [`reference_session`] of a log already read (and its pin checked) with [`read_pinned`].
pub fn session_of(text: &str) -> Vec<Load> {
    loads_of(text, true)
}

fn loads(path: &Path, keep_last_frames: bool) -> Vec<Load> {
    loads_of(&read_pinned(path).0, keep_last_frames)
}

fn loads_of(text: &str, keep_last_frames: bool) -> Vec<Load> {
    let mut loads: Vec<Load> = Vec::new();
    // `true` while reading a load; `false` between a load's baselines and the next level change, when calls go to
    // the last load's frames.
    let mut loading = true;
    let mut cur = Load { map: String::new(), deactivate_t: None, calls: Vec::new(), frames: Vec::new(), frame_calls: Vec::new() };
    let mut open: Vec<usize> = Vec::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("JSON line");
        let k = v["k"].as_str().unwrap_or("");
        let name = v["fn"].as_str().unwrap_or("").to_owned();
        let depth = v["d"].as_u64().unwrap_or(0) as u32;
        if !loading && (k == "call" || k == "enter") && depth == 0 && name == "dll.ServerDeactivate" {
            loading = true;
            cur = Load { map: String::new(), deactivate_t: v["t"].as_f64().map(|t| t as f32), calls: Vec::new(), frames: Vec::new(), frame_calls: Vec::new() };
            open.clear();
        }
        if !loading && k == "frame" {
            if let Some(l) = loads.last_mut() {
                l.frames.push((v["t"].as_f64().unwrap_or(0.0) as f32, v["ft"].as_f64().unwrap_or(0.0) as f32));
            }
            continue;
        }
        // The spy's own records (`spy.step`: a scenario step; it wraps no game call): not part of either sequence.
        if name.starts_with("spy.") {
            continue;
        }
        let out = if loading {
            &mut cur.calls
        } else {
            match loads.last_mut() {
                Some(l) => &mut l.frame_calls,
                None => continue,
            }
        };
        if k == "exit" {
            if let Some(i) = open.pop() {
                if out[i].result.is_none() {
                    out[i].result = c_result(&name, &v["r"]);
                }
                flatten("r", &v["r"], &mut out[i].facts);
            }
            continue;
        }
        if k != "call" && k != "enter" {
            continue;
        }
        // The baselines (`SV_CreateBaseline`: `CreateBaseline` per entity, then `CreateInstancedBaselines`): the
        // engine makes its own until M2 routes them through the game, so they are left out of both sequences.
        if !loading && depth == 0 && name == "dll.CreateInstancedBaselines" {
            continue;
        }
        if name == "dll.CreateBaseline" {
            if loading {
                loading = false;
                let mut l = std::mem::replace(&mut cur, Load { map: String::new(), deactivate_t: None, calls: Vec::new(), frames: Vec::new(), frame_calls: Vec::new() });
                l.map = l.calls.iter().find(|c| c.name == "dll.ServerActivate").and_then(|c| c.facts.get("a.map").cloned()).unwrap_or_default();
                loads.push(l);
                open.clear();
            }
            continue;
        }
        if name == "dll.ResetGlobalState" && out.last().is_some_and(|l| l.name == name && l.depth == depth) {
            continue;
        }
        let a = &v["a"];
        // An `enter`'s answer is on its `exit`.
        let result = if k == "enter" { None } else { c_result(&name, &v["r"]) };
        let mut facts = std::collections::BTreeMap::new();
        if let Some(t) = v.get("t").and_then(fact_text) {
            facts.insert("t".to_owned(), t);
        }
        flatten("a", a, &mut facts);
        if k == "call" {
            flatten("r", &v["r"], &mut facts);
        }
        let call = Call { depth, entity: edict(&a["e"]), arg: c_arg(&name, a), result, name, facts };
        if k == "enter" {
            open.push(out.len());
        }
        out.push(call);
    }
    // The frames after the last load end with the session, not with a level change.
    if let Some(l) = loads.last_mut().filter(|_| !keep_last_frames) {
        l.frames.clear();
        l.frame_calls.clear();
    }
    loads
}

/// Our sequence: the adapter's whole log of the map load.
pub fn ours(log: &[report::LogLine]) -> Vec<Call> {
    let mut out = Vec::new();
    for l in log {
        out.push(Call {
            depth: l.depth,
            name: l.name.clone(),
            entity: l.entity.map(|(i, s)| format!("{i}.{s}")),
            arg: l.arg.clone(),
            result: l.result.clone(),
            facts: l.facts.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        });
    }
    out
}

/// Known difference, allowed and named: ReGameDLL's rules compare three members the constructor never sets
/// (`m_flForceCameraValue`, `m_flForceChaseCamValue`, `m_flFadeToBlackValue`: `gamerules.h:826-828`, compared at
/// `multiplay_gamerules.cpp:2415-2417`, constructor at `:366`, plain `operator new`) with the camera cvars, and send
/// `ForceCam` to everyone when they differ. Whether the first `Think` sends it depends on what `malloc` returned for
/// the rules object: zeroed memory in the C reference run, reused heap here. Our run may hold that one message
/// (`MSG_ALL`, three bytes) in the first `StartFrame` where the reference has none; it is taken out before comparing.
/// Returns how many were taken out.
pub fn drop_uninitialized_force_cam(want: &[Call], got: &mut Vec<Call>) -> usize {
    let id = got.iter().find(|c| c.name == "eng.RegUserMsg" && c.arg.as_deref() == Some("ForceCam")).and_then(|c| c.result.clone());
    let Some(id) = id else { return 0 };
    drop_force_cam(want, got, &id)
}

/// [`drop_uninitialized_force_cam`] for a later map load, whose log no longer registers the message: `id` is the
/// number `ForceCam` got at the first load. ReGameDLL makes a new rules object at every map's `worldspawn`
/// (`dlls/world.cpp:292`), so the same uninitialised members are compared after every level change.
pub fn drop_force_cam(want: &[Call], got: &mut Vec<Call>, id: &str) -> usize {
    let begin = format!("2 {id}");
    let first_frame = |v: &[Call]| v.iter().position(|c| c.name == "dll.StartFrame");
    let (Some(w), Some(g)) = (first_frame(want), first_frame(got)) else { return 0 };
    let nested = |v: &[Call], at: usize| v[at + 1..].iter().take_while(|c| c.depth > v[at].depth).count();
    let has = |v: &[Call], at: usize| v[at + 1..at + 1 + nested(v, at)].iter().position(|c| c.name == "eng.MessageBegin" && c.arg.as_deref() == Some(begin.as_str()));
    match (has(want, w), has(got, g)) {
        (None, Some(i)) if got.get(g + 2 + i).is_some_and(|c| c.name == "eng.MessageEnd") => {
            got.drain(g + 1 + i..g + 3 + i);
            1
        }
        _ => 0,
    }
}

pub fn line(c: &Call) -> String {
    let f = |o: &Option<String>| o.as_deref().map_or(String::new(), |s| s.escape_debug().to_string());
    let t = c.facts.get("t").map_or(String::new(), |t| format!(" t={t}"));
    format!("{}{} e={} a={} r={}{t}", "  ".repeat(c.depth as usize), c.name, f(&c.entity), f(&c.arg), f(&c.result))
}

pub fn dump(path: &Path, calls: &[Call]) {
    let mut s = String::new();
    for c in calls {
        let _ = writeln!(s, "{}", line(c));
    }
    std::fs::write(path, s).expect("write");
}

/// Per function: (compared, equal, recorded only by the reference) for edict, argument and answer.
#[derive(Default)]
pub struct Tally {
    pub calls: u32,
    pub field: [(u32, u32, u32); 3],
}

/// What [`compare`] measured.
pub struct Summary {
    /// (equal, compared) for edicts, arguments and answers.
    pub fields: [(u32, u32); 3],
    /// Facts equal and compared, and over how many (function, key) pairs.
    pub facts: (u32, u32, usize),
    /// The (function, key) pairs only the reference records, with their call counts.
    pub only_ref: std::collections::BTreeMap<(String, String), u32>,
}

/// The comparison of M1 (6b, 6b-R review M3), for any pair of call sequences: call for call (names and depth), then
/// edict, argument and answer wherever both record them, then every fact both record. Writes `{tag}fields.tsv` and
/// `{tag}facts.tsv` into `out` and panics, with the first differences, on any difference. `label` names the
/// comparison in messages.
pub fn compare(want: &[Call], got: &[Call], out: &Path, tag: &str, label: &str) -> Summary {
    // The sequence, call for call.
    let first_diff = want.iter().zip(got).position(|(a, b)| a.depth != b.depth || a.name != b.name);
    if let Some(i) = first_diff.or((want.len() != got.len()).then_some(want.len().min(got.len()))) {
        let show = |v: &[Call]| v.iter().enumerate().skip(i.saturating_sub(8)).take(16).map(|(n, c)| format!("{n:6} {}", line(c))).collect::<Vec<_>>().join("\n");
        panic!("call logs differ at {i} (reference {} calls, ours {}):\n-- reference\n{}\n-- ours\n{}", want.len(), got.len(), show(want), show(got));
    }

    // What each call was about and what it answered, wherever both logs record it.
    let mut tally: std::collections::BTreeMap<&str, Tally> = Default::default();
    let mut diffs: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for (n, (c, o)) in want.iter().zip(got).enumerate() {
        let t = tally.entry(c.name.as_str()).or_default();
        t.calls += 1;
        for (k, (w, g)) in [(&c.entity, &o.entity), (&c.arg, &o.arg), (&c.result, &o.result)].into_iter().enumerate() {
            match (w, g) {
                (Some(w), Some(g)) => {
                    t.field[k].0 += 1;
                    if w == g {
                        t.field[k].1 += 1;
                    } else if diffs.len() < 40 {
                        diffs.push(format!("{n}: {} {}: reference {w:?}, ours {g:?}", c.name, ["edict", "argument", "answer"][k]));
                    }
                }
                (Some(w), None) => {
                    t.field[k].2 += 1;
                    if missing.len() < 40 {
                        missing.push(format!("{n}: {} {}: reference {w:?}, ours none", c.name, ["edict", "argument", "answer"][k]));
                    }
                }
                _ => {}
            }
        }
    }
    let mut table = String::from("function\tcalls\tedict equal/compared\targument equal/compared\tanswer equal/compared\tnot recorded by us (edict, argument, answer)\n");
    let mut sums = [(0, 0, 0); 3];
    for (f, t) in &tally {
        let [e, a, r] = t.field;
        let _ = writeln!(table, "{f}\t{}\t{}/{}\t{}/{}\t{}/{}\t{} {} {}", t.calls, e.1, e.0, a.1, a.0, r.1, r.0, e.2, a.2, r.2);
        for k in 0..3 {
            sums[k].0 += t.field[k].0;
            sums[k].1 += t.field[k].1;
            sums[k].2 += t.field[k].2;
        }
    }
    std::fs::write(out.join(format!("{tag}fields.tsv")), &table).unwrap();
    eprintln!(
        "{label} fields: edicts {}/{} equal, arguments {}/{}, answers {}/{} (not recorded by us: {} edicts, {} arguments, {} answers; table in {})",
        sums[0].1, sums[0].0, sums[1].1, sums[1].0, sums[2].1, sums[2].0, sums[0].2, sums[1].2, sums[2].2,
        out.join(format!("{tag}fields.tsv")).display()
    );
    assert!(diffs.is_empty(), "{} differences, first ones:\n{}", diffs.len(), diffs.join("\n"));
    // S4-R R4 (review H5): a column the reference records and ours does not is a gap, not a pass.
    assert!(missing.is_empty(), "{label}: {} edicts, arguments or answers recorded only by the reference, first ones:\n{}", sums.iter().map(|s| s.2).sum::<u32>(), missing.join("\n"));

    // The facts (review M3): every key both logs record for a call, compared; the keys only the reference records
    // counted per function, so what stays uncompared is visible.
    let mut per_key: std::collections::BTreeMap<(String, String), (u32, u32)> = Default::default();
    let mut only_ref: std::collections::BTreeMap<(String, String), u32> = Default::default();
    let mut fact_diffs: Vec<String> = Vec::new();
    for (n, (c, o)) in want.iter().zip(got).enumerate() {
        let column_compared = [c.entity.is_some() && o.entity.is_some(), c.arg.is_some() && o.arg.is_some(), c.result.is_some() && o.result.is_some()];
        for (k, w) in &c.facts {
            match o.facts.get(k) {
                Some(g) => {
                    let t = per_key.entry((c.name.clone(), k.clone())).or_default();
                    t.0 += 1;
                    if normalized(&c.name, k, w) == normalized(&c.name, k, g) {
                        t.1 += 1;
                    } else if fact_diffs.len() < 40 {
                        fact_diffs.push(format!("{n}: {} {} {k}: reference {w:?}, ours {g:?}", c.name, c.entity.as_deref().unwrap_or("")));
                    }
                }
                None if part_of_column(&c.name, k)
                    .is_some_and(|col| column_compared[col] && (col != 0 || c.entity.as_deref() == w.split(':').next())) => {}
                None => *only_ref.entry((c.name.clone(), k.clone())).or_default() += 1,
            }
        }
    }
    let mut table = String::from("function\tkey\tequal/compared\n");
    let (mut compared, mut equal) = (0, 0);
    for ((f, k), (c, e)) in &per_key {
        let _ = writeln!(table, "{f}\t{k}\t{e}/{c}");
        compared += c;
        equal += e;
    }
    table.push_str("\nrecorded only by the reference\nfunction\tkey\tcalls\n");
    for ((f, k), n) in &only_ref {
        let _ = writeln!(table, "{f}\t{k}\t{n}");
    }
    std::fs::write(out.join(format!("{tag}facts.tsv")), &table).unwrap();
    eprintln!(
        "{label} facts: {equal}/{compared} equal over {} (function, key) pairs; {} pairs recorded only by the reference ({})",
        per_key.len(),
        only_ref.len(),
        out.join(format!("{tag}facts.tsv")).display()
    );
    assert!(fact_diffs.is_empty(), "{} fact differences, first ones:\n{}", fact_diffs.len(), fact_diffs.join("\n"));
    let unexplained: Vec<_> = only_ref.keys().filter(|(f, k)| !justified(f, k)).collect();
    assert!(unexplained.is_empty(), "{label}: facts recorded only by the reference, neither compared nor justified: {unexplained:?}");
    Summary { fields: [(sums[0].1, sums[0].0), (sums[1].1, sums[1].0), (sums[2].1, sums[2].0)], facts: (equal, compared, per_key.len()), only_ref }
}
