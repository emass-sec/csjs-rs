// SPDX-License-Identifier: GPL-3.0-or-later
//! What the engine reads from the entity text: the worldspawn's structure at load (`Mod_LoadEntities`,
//! `mod_bmodel.c:2298-2422`), the origins of inline models (`Mod_FindModelOrigin`, `:1334-1385`), and the
//! key/value pairs it spawns entities from (`SV_LoadFromFile` and `SV_ParseEdict`, `sv_game.c:5056-5100`,
//! `:4862-4890`). All use `COM_ParseFile` (no flags) from `csrs-text`, and test only a token's first byte, as the
//! engine does (so a quoted `"{"` opens an entity).

use csrs_text::parse::{parse_file, Flags};

use crate::math::Vec3;
use crate::Error;

/// `MAX_TOKEN` (`engine/common/common.h:135`).
const TOKEN: usize = 2048;
/// `MAX_STRING` (`common/xash3d_types.h:12`), the size of the engine's `string` type.
const STRING: usize = 256;

struct P<'a> {
    text: &'a [u8],
    pos: usize,
}

impl P<'_> {
    /// One token, or `None` where `COM_ParseFile` returns NULL.
    fn next(&mut self) -> Option<Vec<u8>> {
        self.next_sized(TOKEN)
    }
    /// One token parsed into a buffer of `size` bytes.
    fn next_sized(&mut self, size: usize) -> Option<Vec<u8>> {
        let p = parse_file(self.text, self.pos, size, Flags::NONE);
        self.pos = p.next?;
        Some(p.token.text)
    }
}

/// One entity's key/value pairs, in file order.
pub type Pairs = Vec<(Vec<u8>, Vec<u8>)>;

/// The pairs the engine reads to spawn entities, entity by entity, before `SV_ParseEdict`'s rewrites (it then
/// skips empty keys or values and `wad`, orders `classname` first, trims keys and turns `angle` into `angles`;
/// that belongs to the engine's spawn code, not here). Keys are parsed into a `string` (255 bytes kept), values
/// and the opening token into 2048 bytes. The engine's three `Host_Error`s are errors here.
pub fn spawn_pairs(text: &[u8]) -> Result<Vec<Pairs>, Error> {
    let mut p = P { text: csrs_text::cstr(text), pos: 0 };
    let eof = || Error::Host("SV_ParseEdict: EOF without closing brace".into());
    let mut out = Vec::new();
    while let Some(open) = p.next() {
        if first(&open) != b'{' {
            return Err(Error::Host(format!("SV_LoadFromFile: found {} when expecting {{", String::from_utf8_lossy(&open))));
        }
        let mut pairs = Pairs::new();
        loop {
            let key = p.next_sized(STRING).ok_or_else(eof)?;
            if first(&key) == b'}' {
                break;
            }
            let value = p.next().ok_or_else(eof)?;
            if first(&value) == b'}' {
                return Err(Error::Host("SV_ParseEdict: closing brace without data".into()));
            }
            pairs.push((key, value));
        }
        out.push(pairs);
    }
    Ok(out)
}

fn first(t: &[u8]) -> u8 {
    t.first().copied().unwrap_or(0)
}

/// `Mod_LoadEntities` for a world: only the first entity is parsed (`return; // all done`), and a broken one
/// stops the engine. Its keys (`wad`, `message`, ...) set renderer and console state only.
pub fn check_worldspawn(text: &[u8]) -> Result<(), Error> {
    let mut p = P { text: csrs_text::cstr(text), pos: 0 };
    let Some(open) = p.next() else { return Ok(()) };
    if first(&open) != b'{' {
        return Err(Error::Host(format!("Mod_LoadEntities: found {} when expecting {{", String::from_utf8_lossy(&open))));
    }
    loop {
        let key = p.next().ok_or_else(|| Error::Host("Mod_LoadEntities: EOF without closing brace".into()))?;
        if first(&key) == b'}' {
            return Ok(());
        }
        let value = p.next().ok_or_else(|| Error::Host("Mod_LoadEntities: EOF without closing brace".into()))?;
        if first(&value) == b'}' {
            return Err(Error::Host("Mod_LoadEntities: closing brace without data".into()));
        }
    }
}

/// `Mod_FindModelOrigin`: for an inline model whose origin in the file is null, the `origin` of the entity
/// whose `model` is `name` (both compared without case). The engine clears the origin at each entity and
/// stops at the match, so **when no entity names the model the origin is the last entity's** (or zero if it
/// had none) [verified: `:1352-1383`]. Keys are cut to 255 bytes (`Q_strncpy` into a `string`).
pub fn find_model_origin(text: &[u8], name: &[u8], origin: &mut Vec3) -> Result<(), Error> {
    if name.is_empty() || origin.iter().any(|&c| c != 0.0) {
        return Ok(());
    }
    let mut p = P { text: csrs_text::cstr(text), pos: 0 };
    let eof = || Error::Host("Mod_FindModelOrigin: EOF without closing brace".into());
    while let Some(open) = p.next() {
        if first(&open) != b'{' {
            return Err(Error::Host(format!("Mod_FindModelOrigin: found {} when expecting {{", String::from_utf8_lossy(&open))));
        }
        let mut found = false;
        *origin = [0.0; 3];
        loop {
            let key = p.next().ok_or_else(eof)?;
            if first(&key) == b'}' {
                break;
            }
            let key = csrs_text::truncate(&key, 256).to_vec();
            let value = p.next().ok_or_else(eof)?;
            if first(&value) == b'}' {
                return Err(Error::Host("Mod_FindModelOrigin: closing brace without data".into()));
            }
            if csrs_text::eq_ignore_case(&key, b"model") && csrs_text::eq_ignore_case(name, &value) {
                found = true;
            }
            if csrs_text::eq_ignore_case(&key, b"origin") {
                *origin = csrs_text::num::atov::<3>(&value);
            }
        }
        if found {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTS: &[u8] = b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"origin\" \"1 2 3\"\n\"model\" \"*1\"\n}\n{\n\"model\" \"*2\"\n}\n{\n\"classname\" \"info\"\n\"ORIGIN\" \"-8 0.5 9\"\n}\n";

    #[test]
    fn origins_come_from_the_entity_naming_the_model() {
        let mut o = [0.0; 3];
        find_model_origin(ENTS, b"*1", &mut o).unwrap();
        assert_eq!(o, [1.0, 2.0, 3.0]);
        // Named, without an origin: zero.
        let mut o = [0.0; 3];
        find_model_origin(ENTS, b"*2", &mut o).unwrap();
        assert_eq!(o, [0.0; 3]);
        // Named by nobody: the last entity's origin (engine quirk), keys compared without case.
        let mut o = [0.0; 3];
        find_model_origin(ENTS, b"*9", &mut o).unwrap();
        assert_eq!(o, [-8.0, 0.5, 9.0]);
        // A non-null origin from the file is kept.
        let mut o = [4.0, 0.0, 0.0];
        find_model_origin(ENTS, b"*9", &mut o).unwrap();
        assert_eq!(o, [4.0, 0.0, 0.0]);
    }

    #[test]
    fn broken_text_stops_the_engine() {
        assert!(check_worldspawn(ENTS).is_ok());
        assert!(check_worldspawn(b"").is_ok());
        assert!(matches!(check_worldspawn(b"\"classname\""), Err(Error::Host(_))));
        assert!(matches!(check_worldspawn(b"{ \"a\" }"), Err(Error::Host(_))));
        assert!(matches!(check_worldspawn(b"{ \"a\" \"b\""), Err(Error::Host(_))));
        // Only the first entity is checked by Mod_LoadEntities...
        assert!(check_worldspawn(b"{ \"a\" \"b\" } x").is_ok());
        // ...but Mod_FindModelOrigin reads on.
        let mut o = [0.0; 3];
        assert!(matches!(find_model_origin(b"{ \"a\" \"b\" } x", b"*1", &mut o), Err(Error::Host(_))));
        // A quoted brace counts as a brace: only the first byte is tested.
        assert!(check_worldspawn(b"\"{x\" \"a\" \"b\" \"}\"").is_ok());
        // The text ends at a zero byte.
        assert!(check_worldspawn(b"{ \"a\" \"b\" }\0garbage {").is_ok());
    }

    #[test]
    fn spawn_pairs_keep_every_pair_and_cut_keys_to_a_string() {
        let long = [b'k'; 300];
        let mut text = b"{ \"classname\" \"worldspawn\" \"\" \"x\" } { \"".to_vec();
        text.extend_from_slice(&long);
        text.extend_from_slice(b"\" \"v\" \"wad\" \"a.wad\" }");
        let e = spawn_pairs(&text).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0], [(b"classname".to_vec(), b"worldspawn".to_vec()), (Vec::new(), b"x".to_vec())]);
        assert_eq!((e[1][0].0.len(), e[1][1].0.as_slice()), (255, b"wad".as_slice()));
        assert!(matches!(spawn_pairs(b"{ \"a\" \"b\" } x"), Err(Error::Host(_))));
        assert!(matches!(spawn_pairs(b"{ \"a\" }"), Err(Error::Host(_))));
        assert!(matches!(spawn_pairs(b"{ \"a\""), Err(Error::Host(_))));
        assert_eq!(spawn_pairs(b"").unwrap(), Vec::<Pairs>::new());
    }
}
