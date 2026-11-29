// SPDX-License-Identifier: GPL-3.0-or-later
//! Texture names from a WAD2/WAD3 directory (header: magic, lump count,
//! directory offset; each 32-byte entry ends with a 16-byte name). Bounds-checked.

use std::collections::BTreeSet;

use crate::bsp::{name_at, u32_at};

const ENTRY: usize = 32;
const NAME_AT: usize = 16;

/// Lowercased lump names, or `None` if `data` is not a well-formed WAD.
pub fn names(data: &[u8]) -> Option<BTreeSet<String>> {
    let magic = data.get(0..4)?;
    if magic != b"WAD3" && magic != b"WAD2" {
        return None;
    }
    let count = u32_at(data, 4)? as usize;
    let dir = u32_at(data, 8)? as usize;
    let end = count.checked_mul(ENTRY)?.checked_add(dir)?;
    let table = data.get(dir..end)?;
    Some(table.chunks_exact(ENTRY).map(|e| name_at(&e[NAME_AT..])).collect())
}

/// Builds a WAD3 with the given lump names and no lump data (for tests).
#[doc(hidden)]
pub fn synthetic(lumps: &[&str]) -> Vec<u8> {
    let mut data = b"WAD3".to_vec();
    data.extend_from_slice(&(lumps.len() as u32).to_le_bytes());
    data.extend_from_slice(&12u32.to_le_bytes());
    for name in lumps {
        let mut entry = [0u8; ENTRY];
        let n = name.len().min(15);
        entry[NAME_AT..NAME_AT + n].copy_from_slice(&name.as_bytes()[..n]);
        data.extend_from_slice(&entry);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names() {
        let names = names(&synthetic(&["CRATE01", "sky"])).unwrap();
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["crate01", "sky"]);
    }

    #[test]
    fn rejects_malformed() {
        assert!(names(b"").is_none());
        assert!(names(b"PAK0\0\0\0\0\0\0\0\0").is_none());
        let mut data = synthetic(&["a"]);
        data[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(names(&data).is_none());
        data.truncate(20);
        data[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert!(names(&data).is_none());
    }
}
