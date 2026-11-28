// SPDX-License-Identifier: GPL-3.0-or-later
//! Throwaway experiment: read a GoldSrc BSP header and compute the map CRC
//! the way the engine computes it (CRC-32 over lumps 1..15, skipping the
//! entities lump 0). Written from the behaviour described in docs/FEASIBILITY.md (map CRC),
//! not translated from engine code. Prints only metadata, never file contents.
use std::{env, fs::File, io::{Read, Seek, SeekFrom}};

const HEADER_LUMPS: usize = 15;

fn crc32_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for i in 0..256u32 {
        let mut c = i;
        for _ in 0..8 { c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }; }
        t[i as usize] = c;
    }
    t
}

fn main() -> std::io::Result<()> {
    let path = env::args().nth(1).expect("usage: bsp-map-crc <file.bsp>");
    let mut f = File::open(&path)?;
    let mut head = [0u8; 4 + HEADER_LUMPS * 8];
    f.read_exact(&mut head)?;
    let le = |o: usize| u32::from_le_bytes(head[o..o + 4].try_into().unwrap());
    let version = le(0);
    println!("version={version}");
    assert!(version == 30 || version == 29, "not a BSP29/30 file");
    let table = crc32_table();
    let mut crc = 0xFFFF_FFFFu32;
    for lump in 1..HEADER_LUMPS {
        let (ofs, len) = (le(4 + lump * 8) as u64, le(8 + lump * 8) as usize);
        f.seek(SeekFrom::Start(ofs))?;
        let mut buf = vec![0u8; len];
        f.read_exact(&mut buf)?;
        for b in buf { crc = table[((crc as u8) ^ b) as usize] ^ (crc >> 8); }
    }
    // The engine never applies the final XOR (no CRC32_Final call in
    // CRC32_MapFile), so the value on the wire is the raw register.
    println!("map_crc_engine={crc} standard_crc32={}", crc ^ 0xFFFF_FFFF);
    Ok(())
}
