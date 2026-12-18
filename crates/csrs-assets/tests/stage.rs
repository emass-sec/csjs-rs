// SPDX-License-Identifier: GPL-3.0-or-later
//! `stage` on a synthetic game-data tree. No game files are used.

use std::io::Read;

use csrs_assets::manifest::Manifest;
use csrs_assets::scan::{index, scan};
use csrs_assets::{stage, upload};
use sha2::{Digest, Sha256};

mod common;
use common::Fixture;

fn game_data(f: &Fixture) {
    f.file("valve/gfx.wad", b"WAD3 gfx")
        .file("valve/delta.lst", b"delta")
        .file("cstrike/liblist.gam", b"game \"cs\"")
        .file("cstrike/sound/big.wav", &vec![0u8; 100_000])
        .file("cstrike/sound/big_copy.wav", &vec![0u8; 100_000])
        .file("cstrike/sound/tiny.wav", b"tiny");
}

fn planned(f: &Fixture) -> Manifest {
    let idx = index(f.path()).unwrap();
    let mut m = Manifest::new(scan(f.path()).unwrap().files);
    upload::plan(&mut m, &idx, f.path()).unwrap();
    m
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn writes_objects_manifest_and_pointer() {
    let data = Fixture::new("stage-data");
    game_data(&data);
    let out = Fixture::new("stage-out");
    let m = planned(&data);
    let idx = index(data.path()).unwrap();
    let staged = stage::stage(&m, &idx, out.path()).unwrap();
    assert_eq!((staged.written, staged.kept), (m.files.len() - 1, 0), "the two identical files share one object");

    for (name, entry) in &m.files {
        let object = std::fs::read(out.path().join(upload::object_key(&entry.sha256))).unwrap();
        assert_eq!(object.len() as u64, entry.stored_size.unwrap_or(entry.size), "{name}");
        let plain = if entry.stored.is_some() {
            let mut back = Vec::new();
            flate2::read::GzDecoder::new(&object[..]).read_to_end(&mut back).unwrap();
            back
        } else {
            object
        };
        assert_eq!(sha(&plain), entry.sha256, "{name}: the object decodes to the manifest's file");
    }
    assert!(m.files["cstrike/sound/big.wav"].stored.is_some() && m.files["cstrike/sound/tiny.wav"].stored.is_none());

    let key = format!("m/{}.json", stage::build_id(&m.build));
    assert_eq!(staged.manifest_key, key);
    assert!(!key.contains(':') && !key.contains('-'));
    let text = std::fs::read_to_string(out.path().join(&key)).unwrap();
    assert_eq!(Manifest::from_json(&text).unwrap(), m);
    let latest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(out.path().join("m/latest.json")).unwrap()).unwrap();
    assert_eq!(latest["manifest"], key.as_str());
    assert_eq!(latest["build"], m.build.as_str());

    let again = stage::stage(&m, &idx, out.path()).unwrap();
    assert_eq!((again.written, again.kept), (0, m.files.len() - 1), "a rerun keeps complete objects");
}

#[test]
fn refuses_a_folder_inside_a_git_work_tree() {
    let data = Fixture::new("stage-git-data");
    game_data(&data);
    let repo = Fixture::new("stage-git-repo");
    repo.file(".git/HEAD", b"ref: refs/heads/main\n");
    let m = planned(&data);
    let err = stage::stage(&m, &index(data.path()).unwrap(), &repo.path().join("out")).unwrap_err();
    assert!(err.contains("git work tree"), "{err}");
}

#[test]
fn refuses_changed_sources() {
    let data = Fixture::new("stage-changed-data");
    game_data(&data);
    let out = Fixture::new("stage-changed-out");
    let m = planned(&data);
    data.file("cstrike/sound/tiny.wav", b"TINY");
    let err = stage::stage(&m, &index(data.path()).unwrap(), out.path()).unwrap_err();
    assert!(err.contains("differ"), "{err}");
}
