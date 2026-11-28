// SPDX-License-Identifier: GPL-3.0-or-later
//! The asset manifest (design in `docs/assets.md` section 4.1). Only names,
//! sizes and hashes; never file contents. `sets`, `maps` and the storage
//! fields arrive with later tasks (A0.3, A0.4); `format` is frozen in A0.4.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub size: u64,
    /// SHA-256 of the uncompressed file, 64 lowercase hex digits.
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// Keyed by asset name (`valve/...` or `cstrike/...`); sorted, so output is deterministic.
    pub files: BTreeMap<String, FileEntry>,
}

impl Manifest {
    pub fn new(files: BTreeMap<String, FileEntry>) -> Self {
        Manifest { format: FORMAT, files }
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
}
