// SPDX-License-Identifier: GPL-3.0-or-later
//! `scan`: walk a game-data directory and record every shippable file's asset
//! name, size and SHA-256. Only names, sizes and hashes leave this module.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::manifest::FileEntry;
use crate::paths::{self, GAME_DIRS, REQUIRED};

#[derive(Debug)]
pub enum ScanError {
    Io(PathBuf, io::Error),
    /// A game directory is a symbolic link (the packer refuses these too).
    SymlinkedGameDir(PathBuf),
    /// A file name that is not valid UTF-8.
    NonUtf8(PathBuf),
    /// Two files map to the same asset name (for example, differing only in case).
    Duplicate(String),
    /// A produced name fails the browser loader's check (should not happen).
    Invalid(String),
    /// A file the packer and loader require is missing.
    Missing(String),
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScanError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ScanError::SymlinkedGameDir(p) => write!(f, "expected a regular game directory: {}", p.display()),
            ScanError::NonUtf8(p) => write!(f, "file name is not UTF-8: {}", p.display()),
            ScanError::Duplicate(n) => write!(f, "duplicate game file: {n}"),
            ScanError::Invalid(m) => write!(f, "invalid asset path: {m}"),
            ScanError::Missing(n) => write!(f, "required file missing: {n}"),
        }
    }
}

impl std::error::Error for ScanError {}

/// Result of a scan: the files (sorted by asset name) and how many were skipped.
#[derive(Debug, Default)]
pub struct Scan {
    pub files: BTreeMap<String, FileEntry>,
    pub skipped: usize,
}

impl Scan {
    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|f| f.size).sum()
    }
}

/// Size and SHA-256 of bytes already read.
pub fn sha256_bytes(data: &[u8]) -> (u64, String) {
    (data.len() as u64, hex(&Sha256::digest(data)))
}

/// SHA-256 of a file as 64 lowercase hex digits, read in 1 MiB chunks.
pub fn sha256_file(path: &Path) -> io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, hex(&hasher.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|b| [DIGITS[(b >> 4) as usize] as char, DIGITS[(b & 15) as usize] as char]).collect()
}

/// The shippable files of a game-data tree, by asset name, without hashes.
#[derive(Debug, Default)]
pub struct Index {
    /// Asset name -> (path on disk, size).
    pub files: BTreeMap<String, (PathBuf, u64)>,
    /// Lowercased asset name -> asset name (names are unique ignoring case).
    lower: HashMap<String, String>,
    pub skipped: usize,
}

impl Index {
    /// Looks up an asset name ignoring case, as the engine's filesystem does on
    /// the lowercased tree. Returns the canonical asset name.
    pub fn get(&self, asset: &str) -> Option<(&str, &Path, u64)> {
        let name = self.lower.get(&asset.to_lowercase())?;
        let (path, size) = &self.files[name];
        Some((name.as_str(), path.as_path(), *size))
    }
}

/// Walks `root` (a folder holding `valve/` and `cstrike/`, either a Half-Life
/// install or CSJS's prepared `game-data`) with the packer's rules.
pub fn index(root: &Path) -> Result<Index, ScanError> {
    let mut result = Index::default();
    for game in GAME_DIRS {
        let dir = root.join(game);
        let meta = match fs::symlink_metadata(&dir) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ScanError::Io(dir, e)),
        };
        if meta.file_type().is_symlink() {
            return Err(ScanError::SymlinkedGameDir(dir));
        }
        walk(&mut result, game, dir)?;
    }
    Ok(result)
}

/// Walks one game folder given directly (a profile overlay laid over `game`, S4 task 9: `private/s9/game-zbot`
/// stands for `cstrike/`) with the same rules.
pub fn index_game_dir(dir: &Path, game: &str) -> Result<Index, ScanError> {
    let mut result = Index::default();
    if fs::symlink_metadata(dir).map_err(|e| ScanError::Io(dir.to_path_buf(), e))?.file_type().is_symlink() {
        return Err(ScanError::SymlinkedGameDir(dir.to_path_buf()));
    }
    walk(&mut result, game, dir.to_path_buf())?;
    Ok(result)
}

fn walk(result: &mut Index, game: &str, dir: PathBuf) -> Result<(), ScanError> {
    {
        let mut stack = vec![(dir, Vec::<String>::new())];
        while let Some((dir, prefix)) = stack.pop() {
            let entries = fs::read_dir(&dir).map_err(|e| ScanError::Io(dir.clone(), e))?;
            for entry in entries {
                let entry = entry.map_err(|e| ScanError::Io(dir.clone(), e))?;
                let path = entry.path();
                let kind = entry.file_type().map_err(|e| ScanError::Io(path.clone(), e))?;
                // Like Python's rglob + is_file + not is_symlink: symlinks are neither followed nor shipped.
                if kind.is_symlink() {
                    result.skipped += 1;
                    continue;
                }
                let name = entry.file_name().into_string().map_err(|_| ScanError::NonUtf8(path.clone()))?;
                let mut parts = prefix.clone();
                parts.push(name);
                if kind.is_dir() {
                    stack.push((path, parts));
                    continue;
                }
                if !kind.is_file() {
                    result.skipped += 1;
                    continue;
                }
                let borrowed: Vec<&str> = parts.iter().map(String::as_str).collect();
                let Some(asset) = paths::asset_name(game, &borrowed) else {
                    result.skipped += 1;
                    continue;
                };
                paths::validate(&asset).map_err(ScanError::Invalid)?;
                // Case-insensitive check, as the loader does (`paths.has(filename.toLowerCase())`).
                if result.lower.insert(asset.to_lowercase(), asset.clone()).is_some() {
                    return Err(ScanError::Duplicate(asset));
                }
                let size = entry.metadata().map_err(|e| ScanError::Io(path.clone(), e))?.len();
                result.files.insert(asset, (path, size));
            }
        }
    }
    Ok(())
}

/// Scans `root` with the packer's rules and hashes every shippable file.
pub fn scan(root: &Path) -> Result<Scan, ScanError> {
    let index = index(root)?;
    let mut result = Scan { skipped: index.skipped, ..Scan::default() };
    for (asset, (path, _)) in index.files {
        let (size, sha256) = sha256_file(&path).map_err(|e| ScanError::Io(path.clone(), e))?;
        result.files.insert(asset, FileEntry::new(size, sha256));
    }
    for required in REQUIRED {
        if !result.files.contains_key(required) {
            return Err(ScanError::Missing(required.to_string()));
        }
    }
    if !GAME_DIRS.iter().any(|g| result.files.contains_key(&format!("{g}/delta.lst"))) {
        return Err(ScanError::Missing("valve/delta.lst or cstrike/delta.lst".to_string()));
    }
    Ok(result)
}
