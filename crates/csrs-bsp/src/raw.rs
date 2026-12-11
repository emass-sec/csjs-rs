// SPDX-License-Identifier: GPL-3.0-or-later
//! The header and lump table of a version 30 BSP, and the engine's acceptance rules for each lump
//! (`Mod_LoadLump`, `engine/common/mod_bmodel.c:756-955`, with the limits of `srclumps`, `:350-511`).
//!
//! The engine runs the same rules twice: `Mod_TestBmodelLumps` (`:4321-4398`) when the map command checks a
//! world (any error refuses the map, `sv_game.c:849-853`), and `Mod_LoadBmodelLumps` (`:4145-4289`) when it
//! loads another brush model file (any error fails the load). A lump is used only if it passes; a lump that
//! only warns ("too many" without `CHECK_OVERFLOW`, or an absent byte lump) is still used.
//!
//! **Deviation (safety):** the engine never checks that a lump lies inside the file (except, when it looks for
//! Blue Shift's swapped lumps, the two lumps it reads). `csrs-bsp` refuses such a file instead of reading
//! outside it.

use crate::{Error, Lump};

pub const HEADER_SIZE: usize = 4 + 15 * 8;
pub const HLBSP_VERSION: i32 = 30;
pub const Q1BSP_VERSION: i32 = 29;
pub const QBSP2_VERSION: i32 = i32::from_le_bytes(*b"BSP2");
/// `IDEXTRAHEADER` (`bspfile.h:35`): BSP30EXT puts it right after the header.
pub const IDEXTRAHEADER: [u8; 4] = *b"XASH";

/// One row of `srclumps`.
pub struct LumpInfo {
    pub lump: Lump,
    pub name: &'static str,
    pub entry: usize,
    pub min: usize,
    pub max: usize,
    /// `CHECK_OVERFLOW`: more than `max` is an error, not a warning.
    pub check_overflow: bool,
}

/// `srclumps` (`mod_bmodel.c:350-511`) for version 30, with the limits of `bspfile.h:67-89`.
pub const LUMPS: [LumpInfo; 15] = [
    LumpInfo { lump: Lump::Entities, name: "entities", entry: 1, min: 32, max: 0x20_0000, check_overflow: false },
    LumpInfo { lump: Lump::Planes, name: "planes", entry: 20, min: 1, max: 131_072, check_overflow: false },
    LumpInfo { lump: Lump::Textures, name: "textures", entry: 1, min: 1, max: 0x200_0000, check_overflow: false },
    LumpInfo { lump: Lump::Vertexes, name: "vertexes", entry: 12, min: 0, max: 524_288, check_overflow: false },
    LumpInfo { lump: Lump::Visibility, name: "visibility", entry: 1, min: 0, max: 0x100_0000, check_overflow: false },
    LumpInfo { lump: Lump::Nodes, name: "nodes", entry: 24, min: 1, max: 262_144, check_overflow: true },
    LumpInfo { lump: Lump::TexInfo, name: "texinfo", entry: 40, min: 0, max: 262_144, check_overflow: true },
    LumpInfo { lump: Lump::Faces, name: "faces", entry: 20, min: 0, max: 262_144, check_overflow: true },
    LumpInfo { lump: Lump::Lighting, name: "lightmaps", entry: 1, min: 0, max: 0x200_0000, check_overflow: false },
    LumpInfo { lump: Lump::ClipNodes, name: "clipnodes", entry: 8, min: 0, max: 524_288, check_overflow: false },
    LumpInfo { lump: Lump::Leafs, name: "leafs", entry: 28, min: 1, max: 131_072, check_overflow: true },
    LumpInfo { lump: Lump::MarkSurfaces, name: "markfaces", entry: 2, min: 0, max: 524_288, check_overflow: false },
    LumpInfo { lump: Lump::Edges, name: "edges", entry: 4, min: 0, max: 0x10_0000, check_overflow: false },
    LumpInfo { lump: Lump::SurfEdges, name: "surfedges", entry: 4, min: 0, max: 0x20_0000, check_overflow: false },
    LumpInfo { lump: Lump::Models, name: "models", entry: 64, min: 1, max: 2048, check_overflow: true },
];

pub fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
pub fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
pub fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(b, at))
}
pub fn i16_at(b: &[u8], at: usize) -> i16 {
    i16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}
pub fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

/// The lumps of a file that passed the checks.
#[derive(Debug)]
pub struct Raw<'a> {
    /// Per lump (in [`Lump`] order): the bytes, or `None` when the engine treats it as absent.
    pub lumps: [Option<&'a [u8]>; 15],
    /// Blue Shift's layout: the entity and plane lumps swapped in the directory.
    pub blue_shift: bool,
    /// The engine's warnings (it prints them only with `developer` set).
    pub warnings: Vec<String>,
}

impl<'a> Raw<'a> {
    pub fn lump(&self, l: Lump) -> &'a [u8] {
        self.lumps[l as usize].unwrap_or(&[])
    }
    pub fn present(&self, l: Lump) -> bool {
        self.lumps[l as usize].is_some()
    }
    /// The records of a lump, `entry` bytes each.
    pub fn records(&self, l: Lump) -> impl Iterator<Item = &'a [u8]> {
        self.lump(l).chunks_exact(LUMPS[l as usize].entry)
    }
    pub fn count(&self, l: Lump) -> usize {
        self.lump(l).len() / LUMPS[l as usize].entry
    }
}

fn directory(file: &[u8], i: usize) -> (i32, i32) {
    (i32_at(file, 4 + i * 8), i32_at(file, 8 + i * 8))
}

/// The slice of a directory entry, if it lies inside the file.
fn inside(file: &[u8], ofs: i32, len: i32) -> Option<&[u8]> {
    let (o, l) = (usize::try_from(ofs).ok()?, usize::try_from(len).ok()?);
    file.get(o..o.checked_add(l)?)
}

/// `Mod_LumpLooksLikeEntities` (`:3971-3975`): the lump contains `"classname"`.
fn looks_like_entities(lump: &[u8]) -> bool {
    lump.windows(11).any(|w| w == b"\"classname\"")
}

/// The header, Blue Shift detection, and every lump's checks.
pub fn read(file: &[u8]) -> Result<Raw<'_>, Error> {
    if file.len() < HEADER_SIZE {
        return Err(Error::Truncated);
    }
    let version = i32_at(file, 0);
    match version {
        HLBSP_VERSION => {}
        Q1BSP_VERSION => return Err(Error::Unsupported("Quake version 29 (the engine loads it; csrs-bsp reads version 30 only)".into())),
        QBSP2_VERSION => return Err(Error::Unsupported("BSP2 (the engine loads it; csrs-bsp reads version 30 only)".into())),
        v => return Err(Error::Version(v)),
    }
    // BSP30EXT: the extra header right after the standard one (`:4163-4166`, `:4344-4347`).
    if file.len() > HEADER_SIZE + 8 && file[HEADER_SIZE..HEADER_SIZE + 4] == IDEXTRAHEADER {
        return Err(Error::Unsupported("BSP30EXT (Xash's extended version 30)".into()));
    }
    // Blue Shift: the entities directory entry does not look like entities but the planes one does
    // (`Mod_TestBmodelLumps`, `:4350-4362`). Reading either lump from outside the file refuses the map.
    let (eo, el) = directory(file, Lump::Entities as usize);
    let ents = inside(file, eo, el).ok_or_else(|| Error::OutOfRange("the entity lump lies outside the file".into()))?;
    let mut blue_shift = false;
    if !looks_like_entities(ents) {
        let (po, pl) = directory(file, Lump::Planes as usize);
        let planes = inside(file, po, pl).ok_or_else(|| Error::OutOfRange("the plane lump lies outside the file".into()))?;
        blue_shift = looks_like_entities(planes);
    }
    let mut out = Raw { lumps: [None; 15], blue_shift, warnings: Vec::new() };
    let mut errors = Vec::new();
    for info in &LUMPS {
        let mut slot = info.lump as usize;
        if blue_shift && (info.lump == Lump::Entities || info.lump == Lump::Planes) {
            slot = 1 - slot;
        }
        let (ofs, len) = directory(file, slot);
        // "lump is unused by engine": a zero offset means absent, whatever the length.
        if ofs == 0 {
            continue;
        }
        if len <= 0 {
            if info.entry == 1 {
                out.warnings.push(format!("no {}", info.name));
            } else if info.min > 0 {
                errors.push(format!("no {}", info.name));
            }
            continue;
        }
        let len = len as usize;
        if len % info.entry != 0 {
            errors.push(format!("{}: size {len} is not a multiple of {}", info.name, info.entry));
            continue;
        }
        let n = len / info.entry;
        if n < info.min {
            errors.push(format!("no {} ({n} below the minimum {})", info.name, info.min));
            continue;
        }
        if n > info.max {
            if info.check_overflow {
                errors.push(format!("too many {} ({n})", info.name));
                continue;
            }
            out.warnings.push(format!("too many {} ({n})", info.name));
        }
        match inside(file, ofs, len as i32) {
            Some(b) => out.lumps[info.lump as usize] = Some(b),
            None => return Err(Error::OutOfRange(format!("the {} lump lies outside the file", info.name))),
        }
    }
    if !errors.is_empty() {
        return Err(Error::Lumps(errors));
    }
    Ok(out)
}
