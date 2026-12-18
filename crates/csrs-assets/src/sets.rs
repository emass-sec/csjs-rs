// SPDX-License-Identifier: GPL-3.0-or-later
//! `sets`: turn per-map `deps` results and server traces into the manifest's
//! `global` set and per-map sets (design in `docs/assets.md` section 4.5).
//!
//! - A trace is filtered to manifest names. Directories and paths the packer
//!   does not ship drop out. WADs and BSPs are dropped too: the server opens
//!   every WAD and every map at startup, and `deps` already names the map's
//!   own BSP and the WADs it really uses.
//! - `global` = the intersection of all filtered traces.
//! - `maps[m]` = (deps(m) ∪ trace(m)) − global. Files in `global` are left
//!   out of map sets because the loader always holds `global`.

use std::collections::{BTreeMap, BTreeSet};

use crate::deps::Deps;
use crate::manifest::{Manifest, MapSet};
use crate::paths::suffix;
use crate::scan::Index;

/// A raw trace reduced to manifest names, with counts of what was dropped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trace {
    pub assets: BTreeSet<String>,
    /// Paths ending in `/` (directories the engine opened to list them).
    pub dirs: usize,
    /// Paths that are not shippable files (other directories, files the packer skips).
    pub unlisted: usize,
    pub wads: usize,
    pub bsps: usize,
}

/// Filters one map's raw trace (paths relative to the game-data root).
pub fn filter(index: &Index, raw: &[String]) -> Trace {
    let mut trace = Trace::default();
    for line in raw.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if line.ends_with('/') {
            trace.dirs += 1;
            continue;
        }
        let Some((name, _, _)) = index.get(line) else {
            trace.unlisted += 1;
            continue;
        };
        match suffix(name) {
            ".wad" => trace.wads += 1,
            ".bsp" => trace.bsps += 1,
            _ => {
                trace.assets.insert(name.to_string());
            }
        }
    }
    trace
}

/// What `apply` did, for the summary on stderr.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub global_files: usize,
    pub global_bytes: u64,
    /// Per map: (files from deps, files from the trace outside global, map-set files, map-set bytes).
    pub maps: BTreeMap<String, (usize, usize, usize, u64)>,
}

/// Writes `sets.global` and `maps` into `manifest` from each map's deps and
/// filtered trace. Every name must be a manifest file with the size the index
/// saw, so a manifest built from other game data is refused.
pub fn apply(manifest: &mut Manifest, index: &Index, inputs: &BTreeMap<String, (Deps, Trace)>) -> Result<Summary, String> {
    let mut traces = inputs.values().map(|(_, t)| &t.assets);
    let first = traces.next().ok_or("no traced maps")?.clone();
    let global: BTreeSet<String> = traces.fold(first, |acc, t| acc.intersection(t).cloned().collect());

    let size = |name: &str| -> Result<u64, String> {
        let entry = manifest.files.get(name).ok_or_else(|| format!("{name} is not in the manifest (stale manifest?)"))?;
        match index.get(name) {
            Some((_, _, s)) if s == entry.size => Ok(entry.size),
            _ => Err(format!("{name}: manifest size {} does not match the game data (stale manifest?)", entry.size)),
        }
    };

    let mut global_bytes = 0;
    for name in &global {
        global_bytes += size(name)?;
    }
    let mut maps = BTreeMap::new();
    let mut summary = Summary { global_files: global.len(), global_bytes, maps: BTreeMap::new() };
    for (map, (deps, trace)) in inputs {
        let from_trace = trace.assets.difference(&global).count();
        let files: BTreeSet<&String> =
            deps.files.keys().chain(trace.assets.iter()).filter(|n| !global.contains(*n)).collect();
        let mut bytes = 0;
        for name in &files {
            bytes += size(name)?;
        }
        summary.maps.insert(map.clone(), (deps.files.len(), from_trace, files.len(), bytes));
        maps.insert(map.clone(), MapSet { files: files.into_iter().cloned().collect(), bytes });
    }
    manifest.sets.insert("global".to_string(), global.into_iter().collect());
    manifest.maps = maps;
    Ok(summary)
}

/// Reads base lists into manifest names. A line is a name or a pattern in which `*` stands for
/// any run of characters other than `/` (`cstrike/gfx/vgui/*.tga`); `#` starts a comment. A
/// pattern that matches no manifest file is an error, as a name outside the manifest is in
/// `apply_base`: a stale rule should fail the build, not shrink the set without a word. Each
/// list is `(label, text)`; the label names the list in errors.
pub fn base_names(manifest: &Manifest, lists: &[(String, String)]) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for (label, text) in lists {
        for (i, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if !line.contains('*') {
                names.insert(line.to_string());
                continue;
            }
            let hits: Vec<&String> = manifest.files.keys().filter(|n| glob(line, n)).collect();
            if hits.is_empty() {
                return Err(format!("{label}:{}: {line} matches no manifest file", i + 1));
            }
            names.extend(hits.into_iter().cloned());
        }
    }
    Ok(names)
}

/// `*` matches any run of characters other than `/`; everything else matches itself.
pub(crate) fn glob(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((head, tail)) => {
            let Some(rest) = name.strip_prefix(head) else { return false };
            // Try every split of `rest` that keeps the star's part free of `/`.
            let mut end = 0;
            loop {
                if glob(tail, &rest[end..]) {
                    return true;
                }
                match rest[end..].chars().next() {
                    Some(c) if c != '/' => end += c.len_utf8(),
                    _ => return false,
                }
            }
        }
    }
}

/// What `apply_base` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseSummary {
    pub files: usize,
    pub bytes: u64,
    /// Names in the list that were already in `global` (left there).
    pub in_global: usize,
    /// Map-set entries removed because they moved to `base`.
    pub removed_from_maps: usize,
}

/// Sets `sets.base` from a list of asset names (A0.7: the client-only files
/// recorded in a browser session) and removes them from every map set, whose
/// `bytes` are recomputed. Names already in `global` stay there only. Every
/// name must be a manifest file. Storage fields (`plan-upload`) are kept.
pub fn apply_base(manifest: &mut Manifest, names: &BTreeSet<String>) -> Result<BaseSummary, String> {
    if let Some(missing) = names.iter().find(|n| !manifest.files.contains_key(*n)) {
        return Err(format!("{missing}: not in the manifest"));
    }
    let global: BTreeSet<String> = manifest.sets.get("global").cloned().unwrap_or_default().into_iter().collect();
    let base: Vec<String> = names.iter().filter(|n| !global.contains(*n)).cloned().collect();
    let size = |n: &str| manifest.files[n].size;
    let bytes = base.iter().map(|n| size(n)).sum();
    let in_base: BTreeSet<&String> = base.iter().collect();
    let mut removed = 0;
    let mut maps = manifest.maps.clone();
    for set in maps.values_mut() {
        let before = set.files.len();
        set.files.retain(|n| !in_base.contains(n));
        removed += before - set.files.len();
        set.bytes = set.files.iter().map(|n| size(n)).sum();
    }
    let summary = BaseSummary { files: base.len(), bytes, in_global: names.len() - base.len(), removed_from_maps: removed };
    manifest.maps = maps;
    if base.is_empty() {
        manifest.sets.remove("base");
    } else {
        manifest.sets.insert("base".to_string(), base);
    }
    Ok(summary)
}
