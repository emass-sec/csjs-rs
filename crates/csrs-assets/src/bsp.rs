// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal, bounds-checked reader for the parts of a GoldSrc BSP (version 30)
//! that name other files: the entity lump and the texture lump. Written from
//! the file-format facts in `docs/assets.md`, not translated from engine code.
//! Malformed input gives an error, never a panic.

use std::fmt;

pub const VERSION: u32 = 30;
pub const LUMP_ENTITIES: usize = 0;
pub const LUMP_TEXTURES: usize = 2;
const LUMPS: usize = 15;
const MIPTEX_NAME: usize = 16;
/// name[16], width, height, then offsets[4]: `offsets[0]` is at byte 24.
const MIPTEX_HEADER: usize = MIPTEX_NAME + 4 * 2 + 4 * 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BspError {
    TooShort,
    Version(u32),
    LumpOutOfRange(usize),
    BadTextureLump,
}

impl fmt::Display for BspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BspError::TooShort => write!(f, "file too short for a BSP header"),
            BspError::Version(v) => write!(f, "BSP version {v}, only {VERSION} is supported"),
            BspError::LumpOutOfRange(i) => write!(f, "lump {i} lies outside the file"),
            BspError::BadTextureLump => write!(f, "texture lump is malformed"),
        }
    }
}

impl std::error::Error for BspError {}

/// Reads a little-endian u32 at `offset`, or `None` past the end.
pub(crate) fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// A NUL-terminated name from a fixed-size field, lowercased (lookups are case-insensitive).
pub(crate) fn name_at(field: &[u8]) -> String {
    let n = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..n]).to_ascii_lowercase()
}

/// One texture reference in the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    /// Lowercased name.
    pub name: String,
    /// True when the pixels are not in the BSP (`offsets[0] == 0`) and must
    /// come from a WAD named by the worldspawn `wad` key.
    pub external: bool,
}

/// One entity: its key/value pairs in file order, keys lowercased.
pub type Entity = Vec<(String, String)>;

pub struct Bsp<'a> {
    data: &'a [u8],
}

impl<'a> Bsp<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, BspError> {
        let version = u32_at(data, 0).ok_or(BspError::TooShort)?;
        if data.len() < 4 + LUMPS * 8 {
            return Err(BspError::TooShort);
        }
        if version != VERSION {
            return Err(BspError::Version(version));
        }
        let bsp = Bsp { data };
        for i in 0..LUMPS {
            bsp.lump(i)?;
        }
        Ok(bsp)
    }

    pub fn lump(&self, i: usize) -> Result<&'a [u8], BspError> {
        let offset = u32_at(self.data, 4 + i * 8).ok_or(BspError::TooShort)? as usize;
        let length = u32_at(self.data, 8 + i * 8).ok_or(BspError::TooShort)? as usize;
        let end = offset.checked_add(length).ok_or(BspError::LumpOutOfRange(i))?;
        self.data.get(offset..end).ok_or(BspError::LumpOutOfRange(i))
    }

    pub fn entities(&self) -> Result<Vec<Entity>, BspError> {
        Ok(parse_entities(&String::from_utf8_lossy(self.lump(LUMP_ENTITIES)?)))
    }

    /// Every miptex entry, in lump order. Entries with offset -1 (no texture) are skipped.
    pub fn textures(&self) -> Result<Vec<Texture>, BspError> {
        let lump = self.lump(LUMP_TEXTURES)?;
        if lump.is_empty() {
            return Ok(Vec::new());
        }
        let count = u32_at(lump, 0).ok_or(BspError::BadTextureLump)? as usize;
        if count > lump.len() / 4 {
            return Err(BspError::BadTextureLump);
        }
        let mut textures = Vec::with_capacity(count);
        for i in 0..count {
            let offset = u32_at(lump, 4 + i * 4).ok_or(BspError::BadTextureLump)? as i32;
            if offset < 0 {
                continue;
            }
            let offset = offset as usize;
            let header = lump.get(offset..offset + MIPTEX_HEADER).ok_or(BspError::BadTextureLump)?;
            textures.push(Texture { name: name_at(&header[..MIPTEX_NAME]), external: u32_at(header, 24) == Some(0) });
        }
        Ok(textures)
    }
}

/// Parses `{ "key" "value" ... }` blocks. Text outside quotes other than braces is ignored.
pub fn parse_entities(text: &str) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut current: Option<Entity> = None;
    let mut key: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                current = Some(Vec::new());
                key = None;
            }
            '}' => {
                if let Some(entity) = current.take() {
                    out.push(entity);
                }
                key = None;
            }
            '"' => {
                let token: String = chars.by_ref().take_while(|&c| c != '"').collect();
                if let Some(entity) = current.as_mut() {
                    match key.take() {
                        None => key = Some(token.to_ascii_lowercase()),
                        Some(k) => entity.push((k, token)),
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The value of `key` in `entity` (first occurrence).
pub fn value<'e>(entity: &'e Entity, key: &str) -> Option<&'e str> {
    entity.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_parse() {
        let e = parse_entities("{\n\"classname\" \"worldspawn\"\n\"WAD\" \"a.wad\"\n}\n{ \"model\" \"*1\" }\n");
        assert_eq!(e.len(), 2);
        assert_eq!(value(&e[0], "wad"), Some("a.wad"));
        assert_eq!(value(&e[1], "model"), Some("*1"));
    }

    #[test]
    fn entities_ignore_stray_tokens() {
        let e = parse_entities("\"outside\" \"x\" { \"k\" \"v\" \"dangling\" } { \"k2\" \"v2\" }");
        assert_eq!(e, vec![vec![("k".into(), "v".into())], vec![("k2".into(), "v2".into())]]);
    }

    #[test]
    fn rejects_bad_headers() {
        assert_eq!(Bsp::parse(&[]).err(), Some(BspError::TooShort));
        assert_eq!(Bsp::parse(&[30, 0, 0, 0]).err(), Some(BspError::TooShort));
        let mut data = vec![0u8; 4 + LUMPS * 8];
        data[0] = 29;
        assert_eq!(Bsp::parse(&data).err(), Some(BspError::Version(29)));
        data[0] = 30;
        assert!(Bsp::parse(&data).is_ok());
        data[4..8].copy_from_slice(&1000u32.to_le_bytes());
        data[8..12].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(Bsp::parse(&data).err(), Some(BspError::LumpOutOfRange(0)));
        data[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Bsp::parse(&data).err(), Some(BspError::LumpOutOfRange(0)));
    }

    #[test]
    fn rejects_bad_texture_lump() {
        let header = 4 + LUMPS * 8;
        let mut data = vec![0u8; header];
        data[0] = 30;
        // texture lump: count 1, offset 100 (past the lump)
        let lump = [1u32.to_le_bytes(), 100u32.to_le_bytes()].concat();
        data[4 + LUMP_TEXTURES * 8..8 + LUMP_TEXTURES * 8].copy_from_slice(&(header as u32).to_le_bytes());
        data[8 + LUMP_TEXTURES * 8..12 + LUMP_TEXTURES * 8].copy_from_slice(&(lump.len() as u32).to_le_bytes());
        data.extend_from_slice(&lump);
        assert_eq!(Bsp::parse(&data).unwrap().textures().err(), Some(BspError::BadTextureLump));
        // a huge count is rejected before allocating
        data[header..header + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Bsp::parse(&data).unwrap().textures().err(), Some(BspError::BadTextureLump));
    }
}
