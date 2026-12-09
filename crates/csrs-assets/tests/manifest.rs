// SPDX-License-Identifier: GPL-3.0-or-later
//! Manifest format 1 (A0.4): round trips, the frozen schema, and rejections.
//! Synthetic data only.

use std::collections::BTreeSet;

use csrs_assets::manifest::{Manifest, FORMAT};
use serde_json::{json, Value};

const SCHEMA: &str = include_str!("../schema/manifest-v1.schema.json");
const EXAMPLE: &str = include_str!("../schema/example-v1.json");

fn example() -> Value {
    serde_json::from_str(EXAMPLE).unwrap()
}

fn parse(v: &Value) -> Result<Manifest, String> {
    Manifest::from_json(&v.to_string())
}

#[test]
fn example_round_trips_byte_for_byte() {
    let m = Manifest::from_json(EXAMPLE).unwrap();
    assert_eq!(m.format, FORMAT);
    assert_eq!(m.to_json(), EXAMPLE, "to_json(from_json(x)) == x");
    assert_eq!(Manifest::from_json(&m.to_json()).unwrap(), m);
}

/// Every property the schema defines is one the Rust model writes, and the
/// other way round, using the example (which sets every optional field).
#[test]
fn schema_and_model_agree() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert_eq!(schema["properties"]["format"]["const"], json!(FORMAT));
    let keys = |v: &Value| -> BTreeSet<String> { v.as_object().unwrap().keys().cloned().collect() };
    let ex = example();
    assert_eq!(keys(&schema["properties"]), keys(&ex), "top level");
    let file_keys: BTreeSet<String> = ex["files"].as_object().unwrap().values().flat_map(keys).collect();
    assert_eq!(keys(&schema["$defs"]["file"]["properties"]), file_keys, "file entry");
    let map_keys: BTreeSet<String> = ex["maps"].as_object().unwrap().values().flat_map(keys).collect();
    assert_eq!(keys(&schema["properties"]["maps"]["additionalProperties"]["properties"]), map_keys, "map set");
    let required: Vec<&str> = schema["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(required, ["format", "build", "files"]);
    let file_required = &schema["$defs"]["file"]["required"];
    assert_eq!(file_required, &json!(["size", "sha256"]), "stored and stored_size stay optional");
}

#[test]
fn storage_fields_are_optional_but_paired() {
    let mut v = example();
    let bsp = &mut v["files"]["cstrike/maps/de_example.bsp"];
    bsp.as_object_mut().unwrap().remove("stored");
    assert!(parse(&v).unwrap_err().contains("together"));
    v["files"]["cstrike/maps/de_example.bsp"].as_object_mut().unwrap().remove("stored_size");
    let m = parse(&v).unwrap();
    assert!(!m.to_json().contains("stored"), "identity files carry no storage fields");
}

#[test]
fn format_and_build_are_required() {
    let mut v = example();
    v["format"] = json!(2);
    assert!(parse(&v).unwrap_err().contains("unsupported manifest format 2"));
    v["format"] = json!("1");
    assert!(parse(&v).is_err());
    let mut v = example();
    v.as_object_mut().unwrap().remove("build");
    assert!(parse(&v).is_err());
    let mut v = example();
    v["build"] = json!("yesterday");
    assert!(parse(&v).unwrap_err().contains("build"));
}

type Mutate = Box<dyn Fn(&mut Value)>;

#[test]
fn rejects_malformed_entries() {
    let cases: Vec<(&str, Mutate)> = vec![
        ("unknown top-level field", Box::new(|v| v["extra"] = json!(1))),
        ("unknown file field", Box::new(|v| v["files"]["valve/gfx.wad"]["mtime"] = json!(0))),
        ("uppercase hash", Box::new(|v| v["files"]["valve/gfx.wad"]["sha256"] = json!("A".repeat(64)))),
        ("short hash", Box::new(|v| v["files"]["valve/gfx.wad"]["sha256"] = json!("ab"))),
        ("unknown storage", Box::new(|v| v["files"]["cstrike/maps/de_example.bsp"]["stored"] = json!("br"))),
        ("negative size", Box::new(|v| v["files"]["valve/gfx.wad"]["size"] = json!(-1))),
        ("bad asset name", Box::new(|v| v["files"]["other/x.txt"] = json!({"size": 1, "sha256": "4".repeat(64)}))),
        ("hidden part", Box::new(|v| v["files"]["valve/.x"] = json!({"size": 1, "sha256": "4".repeat(64)}))),
        ("case duplicate", Box::new(|v| v["files"]["valve/GFX.wad"] = json!({"size": 1, "sha256": "4".repeat(64)}))),
        ("unknown set", Box::new(|v| v["sets"]["extra"] = json!([]))),
        ("set member missing", Box::new(|v| v["sets"]["global"] = json!(["valve/none.wad"]))),
        ("unsorted set", Box::new(|v| v["sets"]["global"] = json!(["valve/gfx.wad", "cstrike/sound/example.wav"]))),
        ("map bytes", Box::new(|v| v["maps"]["de_example"]["bytes"] = json!(999))),
        ("uppercase map", Box::new(|v| v["maps"]["DE_X"] = json!({"files": [], "bytes": 0}))),
        ("map field", Box::new(|v| v["maps"]["de_example"]["note"] = json!("x"))),
    ];
    for (what, change) in cases {
        let mut v = example();
        change(&mut v);
        assert!(parse(&v).is_err(), "accepted: {what}");
    }
}
