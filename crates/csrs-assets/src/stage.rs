// SPDX-License-Identifier: GPL-3.0-or-later
//! `stage`: write the upload tree for one manifest into a local folder that is
//! **outside any git work tree** (game bytes never enter a repository):
//!
//! ```text
//! <out>/a/<sha256[0..2]>/<sha256>   one object per distinct content, gzipped when the manifest says so
//! <out>/m/<build-id>.json           the manifest itself
//! <out>/m/latest.json               pointer to it; upload this last
//! ```
//!
//! `<build-id>` is `build` without `-` and `:` (`20261129T011914Z`), which is
//! safe in object keys and file names. Every source file is re-hashed, and
//! every gzipped object must match `stored_size`, so the staged bytes are
//! exactly what the manifest describes. An object that already exists with
//! the expected size is kept (a rerun resumes).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::manifest::{Manifest, Stored};
use crate::scan::Index;
use crate::upload::{gzip, object_key};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Staged {
    pub written: usize,
    pub kept: usize,
    /// Objects found in the shared stage (`--shared`) and not written here.
    pub shared: usize,
    pub bytes: u64,
    /// Object key of the manifest (`m/<build-id>.json`).
    pub manifest_key: String,
}

/// `build` without `-` and `:`.
pub fn build_id(build: &str) -> String {
    build.chars().filter(|c| *c != '-' && *c != ':').collect()
}

/// The body of `m/latest.json`.
pub fn latest_json(manifest: &Manifest) -> String {
    let value = serde_json::json!({
        "format": manifest.format,
        "build": manifest.build,
        "manifest": format!("m/{}.json", build_id(&manifest.build)),
    });
    let mut text = serde_json::to_string_pretty(&value).expect("serializes");
    text.push('\n');
    text
}

/// Refuses `dir` if it or any parent holds `.git`.
pub fn outside_git(dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Some(repo) = dir.ancestors().find(|a| a.join(".git").exists()) {
        return Err(format!("{} is inside the git work tree {}; stage outside any repository", dir.display(), repo.display()));
    }
    Ok(dir)
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().expect("has parent")).map_err(|e| format!("{}: {e}", path.display()))?;
    let tmp = path.with_extension("partial");
    std::fs::write(&tmp, data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn stage(manifest: &Manifest, index: &Index, out: &Path) -> Result<Staged, String> {
    stage_with(manifest, index, None, None, out)
}

/// [`stage`] with a profile overlay (`stage --overlay`, S4 task 9): a name is looked up in the overlay first, then in
/// the game data. With `shared` (`stage --shared`, another staged tree, the reference's), an object that tree already
/// holds with the expected size is not written: `serve --objects` serves it from there. A manifest naming a
/// server-only file is refused ([`crate::profile::check_browser`]).
pub fn stage_with(manifest: &Manifest, index: &Index, overlay: Option<&Index>, shared: Option<&Path>, out: &Path) -> Result<Staged, String> {
    manifest.validate()?;
    crate::profile::check_browser(manifest)?;
    let out = outside_git(out)?;
    let mut result = Staged::default();
    let mut seen = BTreeSet::new();
    for (name, entry) in &manifest.files {
        if !seen.insert(entry.sha256.as_str()) {
            continue;
        }
        let expected = entry.stored_size.unwrap_or(entry.size);
        let path = out.join(object_key(&entry.sha256));
        if std::fs::metadata(&path).map(|m| m.len() == expected).unwrap_or(false) {
            result.kept += 1;
            result.bytes += expected;
            continue;
        }
        if shared.is_some_and(|s| std::fs::metadata(s.join(object_key(&entry.sha256))).map(|m| m.len() == expected).unwrap_or(false)) {
            result.shared += 1;
            continue;
        }
        let in_overlay = overlay.and_then(|o| o.get(name)).filter(|(n, _, _)| n.eq_ignore_ascii_case(name));
        let (_, source, _) = in_overlay
            .or_else(|| index.get(name).filter(|(n, _, _)| *n == name.as_str()))
            .ok_or_else(|| format!("{name}: not in the game data"))?;
        let data = std::fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
        let sha: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        if data.len() as u64 != entry.size || sha != entry.sha256 {
            return Err(format!("{name}: contents differ from the manifest (stale manifest?)"));
        }
        let object = match entry.stored {
            Some(Stored::Gzip) => gzip(&data),
            None => data,
        };
        if object.len() as u64 != expected {
            return Err(format!("{name}: stored size {} but the manifest says {expected}", object.len()));
        }
        write(&path, &object)?;
        result.written += 1;
        result.bytes += expected;
    }
    result.manifest_key = format!("m/{}.json", build_id(&manifest.build));
    write(&out.join(&result.manifest_key), manifest.to_json().as_bytes())?;
    write(&out.join("m/latest.json"), latest_json(manifest).as_bytes())?;
    Ok(result)
}
