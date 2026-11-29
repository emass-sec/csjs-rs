// SPDX-License-Identifier: GPL-3.0-or-later
//! The asset manifest, format 1 (frozen in A0.4; design in `docs/assets.md`
//! section 4.1, JSON schema in `schema/manifest-v1.schema.json`). Only names,
//! sizes and hashes; never file contents.
//!
//! - `format` is the major version. A reader refuses any other value; a
//!   change that old readers would misread needs `format: 2`.
//! - `build` identifies one manifest (it names `m/<build>.json` on the CDN).
//!   Every command that writes a manifest stamps it anew.
//! - `stored`/`stored_size` are optional, so the storage decision can change
//!   without a format change. `sets` and `maps` are omitted when empty.
//!
//! [`Manifest::validate`] checks in Rust what the schema says, plus the
//! cross-references a schema cannot express (set members exist, map bytes add up).

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::deps;
use crate::paths;

pub const FORMAT: u32 = 1;

/// How an object is stored on the CDN when it is not stored as is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stored {
    /// A gzip member (RFC 1952) the client decompresses with `DecompressionStream("gzip")`.
    Gzip,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub size: u64,
    /// SHA-256 of the uncompressed file, 64 lowercase hex digits.
    pub sha256: String,
    /// Absent: the object is the file's bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored: Option<Stored>,
    /// Size of the stored object; present exactly when `stored` is.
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
#[serde(deny_unknown_fields)]
pub struct MapSet {
    /// Asset names, sorted.
    pub files: Vec<String>,
    /// Sum of the files' uncompressed sizes.
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    /// UTC time the manifest was written, `YYYY-MM-DDTHH:MM:SSZ`.
    pub build: String,
    /// Keyed by asset name (`valve/...` or `cstrike/...`); sorted, so output is deterministic.
    pub files: BTreeMap<String, FileEntry>,
    /// Named sets shared by every map (`global`, later `base`), each a sorted list of asset names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sets: BTreeMap<String, Vec<String>>,
    /// Per-map sets, keyed by lowercase map name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub maps: BTreeMap<String, MapSet>,
}

/// Set names a format-1 manifest may hold.
pub const SET_NAMES: [&str; 2] = ["base", "global"];

/// `YYYY-MM-DDTHH:MM:SSZ` for seconds since the Unix epoch (UTC).
pub fn rfc3339(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Civil-from-days (Howard Hinnant's algorithm), for days since 1970-01-01.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3_600, rem % 3_600 / 60, rem % 60)
}

/// The build stamp: `SOURCE_DATE_EPOCH` when set (reproducible output), else now.
pub fn build_stamp() -> String {
    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    rfc3339(secs)
}

fn is_build(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn sorted_unique(list: &[String]) -> bool {
    list.windows(2).all(|w| w[0] < w[1])
}

impl Manifest {
    pub fn new(files: BTreeMap<String, FileEntry>) -> Self {
        Manifest { format: FORMAT, build: build_stamp(), files, sets: BTreeMap::new(), maps: BTreeMap::new() }
    }

    /// Marks the manifest as a new build (call before writing a changed manifest).
    pub fn stamp(&mut self) {
        self.build = build_stamp();
    }

    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("manifest serializes");
        text.push('\n');
        text
    }

    /// Parses and validates a format-1 manifest.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        match value.get("format").and_then(serde_json::Value::as_u64) {
            Some(f) if f == u64::from(FORMAT) => {}
            Some(f) => return Err(format!("unsupported manifest format {f}")),
            None => return Err("missing or invalid \"format\"".to_string()),
        }
        let manifest: Manifest = serde_json::from_value(value).map_err(|e| e.to_string())?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn read(path: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Manifest::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The schema's rules plus cross-references.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("unsupported manifest format {}", self.format));
        }
        if !is_build(&self.build) {
            return Err(format!("build {:?} is not YYYY-MM-DDTHH:MM:SSZ", self.build));
        }
        let mut lower = BTreeSet::new();
        for (name, entry) in &self.files {
            paths::validate(name)?;
            if !lower.insert(name.to_lowercase()) {
                return Err(format!("{name}: duplicate name ignoring case"));
            }
            if !is_sha256(&entry.sha256) {
                return Err(format!("{name}: sha256 is not 64 lowercase hex digits"));
            }
            if entry.stored.is_some() != entry.stored_size.is_some() {
                return Err(format!("{name}: stored and stored_size must be given together"));
            }
        }
        let known = |list: &[String], what: &str| -> Result<(), String> {
            if !sorted_unique(list) {
                return Err(format!("{what}: files must be sorted and unique"));
            }
            match list.iter().find(|n| !self.files.contains_key(*n)) {
                Some(n) => Err(format!("{what}: {n} is not in files")),
                None => Ok(()),
            }
        };
        for (set, list) in &self.sets {
            if !SET_NAMES.contains(&set.as_str()) {
                return Err(format!("unknown set {set:?}"));
            }
            known(list, &format!("sets.{set}"))?;
        }
        for (map, set) in &self.maps {
            if deps::map_name(map).ok().as_deref() != Some(map.as_str()) {
                return Err(format!("invalid map name {map:?}"));
            }
            known(&set.files, &format!("maps.{map}"))?;
            let sum: u64 = set.files.iter().map(|n| self.files[n].size).sum();
            if sum != set.bytes {
                return Err(format!("maps.{map}: bytes {} but files add up to {sum}", set.bytes));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_known_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_798_761_599), "2026-12-31T23:59:59Z");
        assert_eq!(rfc3339(4_102_444_800), "2100-01-01T00:00:00Z");
        assert!(is_build(&rfc3339(4_102_444_800)), "2100-01-01");
    }

    #[test]
    fn build_shape() {
        assert!(is_build("2026-11-28T00:00:00Z"));
        assert!(!is_build("2026-11-28 00:00:00Z"));
        assert!(!is_build("2026-11-28T00:00:00+01:00"));
    }
}
