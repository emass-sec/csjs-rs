// SPDX-License-Identifier: GPL-3.0-or-later
//! The asset manifest (design in `docs/assets.md` section 4.1). Only names,
//! sizes and hashes; never file contents. `scan` fills `files`; `sets` adds
//! `sets` and `maps`; `plan-upload` adds the storage fields. The format is
//! frozen in A0.4; until then optional parts are omitted when empty.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;

/// How an object is stored on the CDN when it is not stored as is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stored {
    /// A gzip member (RFC 1952) the client decompresses with `DecompressionStream("gzip")`.
    Gzip,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub size: u64,
    /// SHA-256 of the uncompressed file, 64 lowercase hex digits.
    pub sha256: String,
    /// Absent: the object is the file's bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored: Option<Stored>,
    /// Size of the stored object, present when `stored` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored_size: Option<u64>,
}

impl FileEntry {
    pub fn new(size: u64, sha256: String) -> Self {
        FileEntry { size, sha256, stored: None, stored_size: None }
    }
}

/// The files one map needs beyond `base` and `global`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapSet {
    /// Asset names, sorted.
    pub files: Vec<String>,
    /// Sum of the files' uncompressed sizes.
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// Keyed by asset name (`valve/...` or `cstrike/...`); sorted, so output is deterministic.
    pub files: BTreeMap<String, FileEntry>,
    /// Named sets shared by every map (`global`, later `base`), each a sorted list of asset names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sets: BTreeMap<String, Vec<String>>,
    /// Per-map sets, keyed by lowercase map name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub maps: BTreeMap<String, MapSet>,
}

impl Manifest {
    pub fn new(files: BTreeMap<String, FileEntry>) -> Self {
        Manifest { format: FORMAT, files, sets: BTreeMap::new(), maps: BTreeMap::new() }
    }

    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("manifest serializes");
        text.push('\n');
        text
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let manifest: Manifest = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if manifest.format != FORMAT {
            return Err(format!("unsupported manifest format {}", manifest.format));
        }
        Ok(manifest)
    }

    pub fn read(path: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Manifest::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
    }
}
