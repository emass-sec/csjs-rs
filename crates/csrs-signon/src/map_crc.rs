// SPDX-License-Identifier: GPL-3.0-or-later
//! The map CRC in `svc_serverdata`, which the client checks against its own copy of the map
//! (`cl_parse.c:946-955`). Both sides compute it with `CRC32_MapFile`
//! (`engine/common/mod_bmodel.c:4000-4067`); the server at map load (`sv_init.c:1028`).
//!
//! From `experiments/bsp-map-crc`, which checked the value against the engine's log for
//! `de_dust2`, and now read in full:
//! - CRC-32 initialised (`0xFFFFFFFF`) but **never finalised**: the wire value is the raw register;
//! - over lumps 1 to 14 in order, skipping the entities lump 0, so entity edits keep the CRC;
//! - the header must be complete and the version 29, 30 or `BSP2`;
//! - a single-player game uses the constant `"HSAX"` and reads no file.
//!
//! The engine reads each lump with `FS_Seek` and `FS_Read`, and this keeps what that does with a
//! damaged header (`filesystem/io.c:520-540`): a lump offset outside the file makes the seek fail,
//! and that lump is read **from wherever the previous one ended**; a lump running past the end of
//! the file contributes the bytes up to the end; a length of 0 or below contributes nothing.

use crate::oob::crc32_update;

/// `('H'<<24)+('S'<<16)+('A'<<8)+'X'`.
pub const SINGLE_PLAYER: u32 = (b'H' as u32) << 24 | (b'S' as u32) << 16 | (b'A' as u32) << 8 | b'X' as u32;
pub const HEADER_LUMPS: usize = 15;
const VERSIONS: [u32; 3] = [29, 30, u32::from_le_bytes(*b"BSP2")];

/// Why the engine computes no CRC (`CRC32_MapFile` returns false). The client then skips the
/// check; the server sends whatever `sv.worldmapCRC` held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCrc {
    ShortHeader,
    Version(u32),
}

/// `CRC32_MapFile` on the bytes of a BSP file, for a multiplayer game.
pub fn map_crc(bsp: &[u8]) -> Result<u32, NoCrc> {
    if bsp.len() < 4 + HEADER_LUMPS * 8 {
        return Err(NoCrc::ShortHeader);
    }
    let le = |o: usize| u32::from_le_bytes(bsp[o..o + 4].try_into().unwrap());
    let version = le(0);
    if !VERSIONS.contains(&version) {
        return Err(NoCrc::Version(version));
    }
    let mut crc = 0xFFFF_FFFF;
    // The file position after the header read.
    let mut pos = 4 + HEADER_LUMPS * 8;
    for lump in 1..HEADER_LUMPS {
        let ofs = le(4 + lump * 8) as i32;
        let len = le(8 + lump * 8) as i32;
        if ofs >= 0 && ofs as usize <= bsp.len() {
            pos = ofs as usize;
        }
        if len <= 0 {
            continue;
        }
        let end = (pos + len as usize).min(bsp.len());
        crc = crc32_update(crc, &bsp[pos..end]);
        pos = end;
    }
    Ok(crc)
}

/// What the engine puts in `sv.worldmapCRC` or `cl.worldmapCRC`: `None` when it computes nothing.
pub fn for_game(bsp: Option<&[u8]>, multiplayer: bool) -> Option<u32> {
    if !multiplayer {
        return Some(SINGLE_PLAYER);
    }
    map_crc(bsp?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic BSP: a header with the given lumps, then their bytes.
    fn bsp(version: u32, lumps: &[(i32, i32)], tail: &[u8]) -> Vec<u8> {
        let mut v = version.to_le_bytes().to_vec();
        for i in 0..HEADER_LUMPS {
            let (o, l) = lumps.get(i).copied().unwrap_or((0, 0));
            v.extend(o.to_le_bytes());
            v.extend(l.to_le_bytes());
        }
        v.extend(tail);
        v
    }

    #[test]
    fn lumps_one_to_fourteen_raw_register() {
        let h = 4 + HEADER_LUMPS as i32 * 8;
        // Lump 0 (entities) covers "ENT", lump 1 "abc", lump 14 "xyz".
        let mut l = vec![(h, 3), (h + 3, 3)];
        l.resize(14, (0, 0));
        l.push((h + 6, 3));
        let f = bsp(30, &l, b"ENTabcxyz");
        assert_eq!(map_crc(&f), Ok(crc32_update(!0, b"abcxyz")));
        // Editing the entities keeps the CRC.
        let g = bsp(30, &l, b"entabcxyz");
        assert_eq!(map_crc(&g), map_crc(&f));
        assert_eq!(map_crc(&bsp(31, &l, b"")), Err(NoCrc::Version(31)));
        assert_eq!(map_crc(&f[..100]), Err(NoCrc::ShortHeader));
        assert_eq!(for_game(None, false), Some(0x4853_4158));
        assert_eq!(for_game(None, true), None);
    }

    #[test]
    fn damaged_headers_read_as_the_engine_reads_them() {
        let h = 4 + HEADER_LUMPS as i32 * 8;
        // Lump 1 "ab", lump 2 with an offset past the end: read from where lump 1 ended ("cd").
        let f = bsp(30, &[(0, 0), (h, 2), (h + 100, 2)], b"abcd");
        assert_eq!(map_crc(&f), Ok(crc32_update(!0, b"abcd")));
        // A lump past the end of the file gives the bytes up to the end.
        let f = bsp(30, &[(0, 0), (h + 2, 50)], b"abcd");
        assert_eq!(map_crc(&f), Ok(crc32_update(!0, b"cd")));
        // A negative length gives nothing.
        let f = bsp(30, &[(0, 0), (h, -1)], b"abcd");
        assert_eq!(map_crc(&f), Ok(!0));
    }
}
