// SPDX-License-Identifier: GPL-3.0-or-later
//! `plan-upload`: decide each object's key and storage, with no network
//! access (design in `docs/assets.md` section 4.2).
//!
//! - Objects are content-addressed: `a/<sha256[0..2]>/<sha256>`, where the
//!   hash is of the uncompressed file. Files with identical contents share one
//!   object.
//! - Each file is gzipped in memory (best compression, no name, mtime 0, so
//!   the output is deterministic). It is stored gzipped only when that saves at
//!   least [`MIN_SAVING_PERCENT`] percent and [`MIN_SAVING_BYTES`] bytes.
//! - Every file is re-hashed first, so a plan never points at bytes that
//!   differ from the manifest.
//!
//! The plan names local sources and object keys only; uploading (and writing
//! the gzipped objects to a staging folder) is task A0.5.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::{Compression, GzBuilder};
use sha2::{Digest, Sha256};

use crate::manifest::{Manifest, Stored};
use crate::paths::suffix;
use crate::scan::Index;

pub const MIN_SAVING_PERCENT: u64 = 10;
pub const MIN_SAVING_BYTES: u64 = 1024;

pub fn object_key(sha256: &str) -> String {
    format!("a/{}/{sha256}", &sha256[..2])
}

/// Deterministic gzip of `data`: no file name, mtime 0, best compression.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzBuilder::new().mtime(0).write(Vec::with_capacity(data.len() / 2 + 64), Compression::best());
    encoder.write_all(data).expect("writing to a Vec");
    encoder.finish().expect("writing to a Vec")
}

/// Whether gzip pays for itself: it must save both minimums.
pub fn worth_gzip(size: u64, gzip_size: u64) -> bool {
    let saved = size.saturating_sub(gzip_size);
    saved >= MIN_SAVING_BYTES && saved * 100 >= size * MIN_SAVING_PERCENT
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub key: String,
    pub stored: Option<Stored>,
    pub size: u64,
    /// Size of the object as uploaded (equals `size` when stored as is).
    pub stored_size: u64,
    /// Source file relative to the game-data root, in its on-disk case.
    pub source: PathBuf,
    /// Asset names with these contents; the first is the source's.
    pub names: Vec<String>,
}

/// Per extension: (files, bytes, gzip size of all, stored bytes).
pub type ExtStats = BTreeMap<String, (usize, u64, u64, u64)>;

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub objects: Vec<Object>,
    pub by_extension: ExtStats,
}

impl Plan {
    pub fn to_tsv(&self) -> String {
        let mut out = String::from("# key\tstored\tsize\tstored_size\tsource\tother_names\n");
        for o in &self.objects {
            let stored = match o.stored {
                Some(Stored::Gzip) => "gzip",
                None => "identity",
            };
            let others = if o.names.len() > 1 { o.names[1..].join(",") } else { "-".to_string() };
            out.push_str(&format!(
                "{}\t{stored}\t{}\t{}\t{}\t{others}\n",
                o.key,
                o.size,
                o.stored_size,
                o.source.display()
            ));
        }
        out
    }

    pub fn summary(&self) -> String {
        let size: u64 = self.objects.iter().map(|o| o.size).sum();
        let stored: u64 = self.objects.iter().map(|o| o.stored_size).sum();
        let gz = self.objects.iter().filter(|o| o.stored.is_some()).count();
        let mut out = format!(
            "{} objects, {size} B uncompressed, {stored} B stored ({:.1}%), {gz} gzipped\n\
             ext\tfiles\tbytes\tgzip_all\tstored",
            self.objects.len(),
            percent(stored, size)
        );
        for (ext, (n, bytes, gzip_all, stored)) in &self.by_extension {
            out.push_str(&format!("\n{ext}\t{n}\t{bytes}\t{gzip_all}\t{stored}"));
        }
        out
    }
}

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        100.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Plans every manifest file and records the storage decision in `manifest`.
pub fn plan(manifest: &mut Manifest, index: &Index, root: &Path) -> Result<Plan, String> {
    let mut plan = Plan::default();
    let mut by_hash: BTreeMap<String, usize> = BTreeMap::new();
    for (name, entry) in manifest.files.iter_mut() {
        let (_, path, _) = index.get(name).filter(|(n, _, _)| *n == name.as_str()).ok_or_else(|| format!("{name}: not in the game data"))?;
        let ext = suffix(name).to_lowercase();
        if let Some(&i) = by_hash.get(&entry.sha256) {
            let object = &mut plan.objects[i];
            object.names.push(name.clone());
            entry.stored = object.stored;
            entry.stored_size = object.stored.map(|_| object.stored_size);
            continue;
        }
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let sha256 = hex(&Sha256::digest(&data));
        if data.len() as u64 != entry.size || sha256 != entry.sha256 {
            return Err(format!("{name}: contents differ from the manifest (stale manifest?)"));
        }
        let gzip_size = gzip(&data).len() as u64;
        let gz = worth_gzip(entry.size, gzip_size);
        let stored_size = if gz { gzip_size } else { entry.size };
        entry.stored = gz.then_some(Stored::Gzip);
        entry.stored_size = gz.then_some(gzip_size);
        let stats = plan.by_extension.entry(ext).or_default();
        *stats = (stats.0 + 1, stats.1 + entry.size, stats.2 + gzip_size, stats.3 + stored_size);
        by_hash.insert(entry.sha256.clone(), plan.objects.len());
        plan.objects.push(Object {
            key: object_key(&entry.sha256),
            stored: entry.stored,
            size: entry.size,
            stored_size,
            source: path.strip_prefix(root).unwrap_or(path).to_path_buf(),
            names: vec![name.clone()],
        });
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_layout() {
        let sha = "ab".to_string() + &"0".repeat(62);
        assert_eq!(object_key(&sha), format!("a/ab/{sha}"));
    }

    #[test]
    fn gzip_is_deterministic_and_round_trips() {
        let data = b"hello hello hello hello hello".repeat(100);
        let a = gzip(&data);
        assert_eq!(a, gzip(&data));
        assert_eq!(&a[4..8], &[0, 0, 0, 0], "mtime must be zero");
        let mut back = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&a[..]), &mut back).unwrap();
        assert_eq!(back, data);
    }

    #[test]
    fn decision_needs_both_minimums() {
        assert!(worth_gzip(100_000, 50_000));
        assert!(!worth_gzip(100_000, 95_000), "5% saving");
        assert!(!worth_gzip(2_000, 1_500), "500 B saving");
        assert!(worth_gzip(10_000, 8_976), "1024 B and >10%");
        assert!(!worth_gzip(100, 200), "gzip larger");
    }
}
