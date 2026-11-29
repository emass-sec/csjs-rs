// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared test helpers: a temporary directory and a synthetic BSP. No game files are used.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

pub struct Fixture(PathBuf);

impl Fixture {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("csrs-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Fixture(dir)
    }

    pub fn file(&self, relative: &str, contents: &[u8]) -> &Self {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
        self
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A BSP30 with only an entity lump and a texture lump. `textures` are
/// (name, external); embedded ones get a nonzero `offsets[0]`.
pub fn synthetic_bsp(entities: &str, textures: &[(&str, bool)]) -> Vec<u8> {
    let header = 4 + 15 * 8;
    let ents = entities.as_bytes().to_vec();
    let mut tex = (textures.len() as u32 + 1).to_le_bytes().to_vec(); // one extra entry with offset -1
    let table = 4 + 4 * (textures.len() + 1);
    for i in 0..textures.len() {
        tex.extend_from_slice(&((table + i * 40) as u32).to_le_bytes());
    }
    tex.extend_from_slice(&(-1i32).to_le_bytes());
    for (name, external) in textures {
        let mut m = [0u8; 40];
        m[..name.len()].copy_from_slice(name.as_bytes());
        m[24..28].copy_from_slice(&(if *external { 0u32 } else { 40 }).to_le_bytes());
        tex.extend_from_slice(&m);
    }
    let mut data = vec![0u8; header];
    data[0] = 30;
    let mut put = |lump: usize, offset: usize, len: usize| {
        data[4 + lump * 8..8 + lump * 8].copy_from_slice(&(offset as u32).to_le_bytes());
        data[8 + lump * 8..12 + lump * 8].copy_from_slice(&(len as u32).to_le_bytes());
    };
    put(0, header, ents.len());
    put(2, header + ents.len(), tex.len());
    data.extend_from_slice(&ents);
    data.extend_from_slice(&tex);
    data
}
