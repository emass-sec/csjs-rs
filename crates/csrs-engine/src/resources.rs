// SPDX-License-Identifier: GPL-3.0-or-later
//! Files the engine reads come through the host (principle P6): natively from the game data folder, in a browser
//! or a test from memory. The engine itself does no I/O.

use std::collections::BTreeMap;

use csrs_game::{EntityStore, ModelKind, Vec3};
use csrs_world::studio::{StudioModel, StudioRef};
use csrs_world::ModelRef;

use crate::Engine;

/// Where the engine's files come from.
pub trait Resources {
    /// The file's bytes, by game path (`models/player.mdl`), or `None` when it is missing.
    fn load(&self, path: &str) -> Option<Vec<u8>>;
    /// The file's size (`FS_FileSize`), for the resource list. The default loads it; a directory host overrides it.
    fn size(&self, path: &str) -> Option<u64> {
        self.load(path).map(|b| b.len() as u64)
    }
    /// A configuration file for `exec` (S4 task 9): the CSJS engine reads one only from the deployed game folder,
    /// never from the read-only data or its archives (`Cmd_ExecScript`, `cmd.c:1222-1241`, `XASH_DEDICATED`). The
    /// default has no game folder.
    fn load_config(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
    /// A description of where the files come from, for messages (no absolute paths in reports).
    fn describe(&self) -> String {
        "resources".into()
    }
    /// Every copy of a file along the search path, first match first (`FS_Search` walks all of them: the decal list
    /// takes `decals.wad` from both `cstrike` and `valve`). The default has one search path.
    fn load_all(&self, path: &str) -> Vec<Vec<u8>> {
        self.load(path).into_iter().collect()
    }
}

/// `Host_InitDecals` (`common/host.c:545-595`): every lump of every `decals.wad`, listed as `FS_Search` names them
/// (`decals/<lump>.<type>`, `filesystem/wad.c:475-540`), sorted bytewise (`stringlistsort`, `filesystem/sys.c:121`),
/// then registered from index 1 without case-insensitive duplicates. Checked against the reference: `{shot1` is
/// 181 and `{shot2` 182, as the C engine answered ReGameDLL (S4 task 6b).
pub(crate) fn decal_list(r: &dyn Resources) -> Vec<String> {
    let mut found: Vec<(String, String)> = Vec::new();
    for data in r.load_all("decals.wad") {
        for (name, kind) in wad_lumps(&data) {
            let ext = match kind {
                0x40 | 0x42 => "lmp",
                0x43 | 0x44 => "mip",
                0x45 | 0x46 => "fnt",
                _ => continue,
            };
            found.push((format!("decals/{name}.{ext}"), name));
        }
    }
    found.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut list: Vec<String> = Vec::new();
    for (_, name) in found {
        if name.is_empty() || list.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
            continue;
        }
        if list.len() + 1 >= MAX_DECALS {
            break;
        }
        list.push(name);
    }
    list
}

/// `MAX_DECALS` (`engine/common/common.h:123`): index 0 stays empty.
const MAX_DECALS: usize = 512;

/// A WAD's lump names (lowercased, as `W_Open` keeps them, `filesystem/wad.c:372`) with their type bytes.
fn wad_lumps(data: &[u8]) -> Vec<(String, u8)> {
    let u32_at = |o: usize| data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let Some(magic) = data.get(0..4) else { return Vec::new() };
    if magic != b"WAD3" && magic != b"WAD2" {
        return Vec::new();
    }
    let (Some(count), Some(dir)) = (u32_at(4), u32_at(8)) else { return Vec::new() };
    let Some(table) = count.checked_mul(32).and_then(|n| n.checked_add(dir)).and_then(|end| data.get(dir..end)) else { return Vec::new() };
    table.chunks_exact(32).map(|e| (String::from_utf8_lossy(csrs_text::cstr(&e[16..32])).to_ascii_lowercase(), e[12])).collect()
}

/// Why a game data root was refused (S4 task 5c: a wrong root once cost 50 unexplained texture-type differences,
/// because `sound/materials.txt` was not found and every texture became concrete).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameDataError {
    /// A file every Counter-Strike server needs is missing; `hint` says what the root probably is instead.
    Missing { file: &'static str, hint: &'static str },
    /// `sound/materials.txt` exists but holds no texture type line.
    EmptyMaterials,
}

impl core::fmt::Display for GameDataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            GameDataError::Missing { file, hint } => write!(f, "game data root: {file} not found ({hint})"),
            GameDataError::EmptyMaterials => write!(f, "game data root: sound/materials.txt has no texture types"),
        }
    }
}

impl std::error::Error for GameDataError {}

/// Checks that `r` is a Counter-Strike game data root as the engine expects it: game paths resolve from the game
/// folder (`cstrike`) with the base game (`valve`) behind it, so `sound/materials.txt` (the movement code's texture
/// types), `delta.lst` (the network field tables) and `models/player.mdl` all load. Returns the materials file.
pub fn validate_game_data(r: &dyn Resources) -> Result<Vec<u8>, GameDataError> {
    const HINT: &str = "the root must be the folder that holds cstrike/ and valve/, searched as cstrike then valve";
    let materials = r.load("sound/materials.txt").ok_or(GameDataError::Missing { file: "sound/materials.txt", hint: HINT })?;
    // A texture type line is a letter and a name (`PM_InitTextureTypes`): at least one must be there.
    let has_type = materials.split(|&b| b == b'\n').any(|l| {
        let l = l.trim_ascii();
        l.len() > 2 && l[0].is_ascii_alphabetic() && l[1].is_ascii_whitespace()
    });
    if !has_type {
        return Err(GameDataError::EmptyMaterials);
    }
    r.load("delta.lst").ok_or(GameDataError::Missing { file: "delta.lst", hint: HINT })?;
    r.size("models/player.mdl").ok_or(GameDataError::Missing { file: "models/player.mdl", hint: HINT })?;
    Ok(materials)
}

/// The lump names of a WAD2/WAD3 directory, lowercased (empty for anything else). The header is the magic, the
/// lump count and the directory offset; each 32-byte entry ends with a 16-byte name.
pub(crate) fn wad_lump_names(data: &[u8]) -> Vec<String> {
    wad_lumps(data).into_iter().map(|(n, _)| n).collect()
}

/// No files at all.
#[derive(Debug, Default)]
pub struct NoResources;

impl Resources for NoResources {
    fn load(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

/// `COM_CheckNastyPath` (`public/crtlib.c:671-704`): an empty path, a `:`, a `..`, a leading `/` or a `/.`.
pub(crate) fn nasty_path(path: &str) -> bool {
    path.is_empty() || path.contains(':') || path.contains("..") || path.starts_with('/') || path.contains("/.")
}

impl<S: csrs_game::EntityStore> crate::Engine<S> {
    /// `COM_FileSize` → `FS_FileSize(name, false)` → `FS_Open` (`filesystem/io.c:86-117`, `:892`): up to two leading
    /// `/` or `\` dropped, a nasty path refused, then the search paths, with the name as given. A backslash is not a
    /// separator there: on a POSIX host `maps\de_dust2.bsp` names a file no game folder has, and the C reference
    /// answers -1 (its bots' navigation files record 4294967295 as the map's size, S4 task 9) [verified: the C
    /// reference's log and the meshes it saved]. No game file has a backslash in its name, so one here is missing.
    pub(crate) fn engine_file_size(&self, path: &str) -> Option<u64> {
        let mut p = path;
        for _ in 0..2 {
            if let Some(rest) = p.strip_prefix(['/', '\\']) {
                p = rest;
            }
        }
        if nasty_path(p) || p.contains('\\') {
            return None;
        }
        self.resources.size(p)
    }
}

/// Files held in memory (tests, the wasm host).
#[derive(Debug, Default)]
pub struct MemResources {
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Resources for MemResources {
    fn load(&self, path: &str) -> Option<Vec<u8>> {
        self.files.iter().find(|(k, _)| k.eq_ignore_ascii_case(path)).map(|(_, v)| v.clone())
    }
    fn describe(&self) -> String {
        format!("{} files in memory", self.files.len())
    }
}

/// `Mod_ForName` for a precached model: a brush submodel by number, a studio model parsed (or preloaded by the
/// host), anything else an empty collision model. A missing studio model leaves the index without a model, as the
/// C engine leaves `sv.models[i]` null (`SV_ModelHandle` then answers nothing).
///
/// Also what the C engine's `model_t` would say about the model (S4 task 6c): its kind and `numframes`, or `None`
/// where `sv.models[i]` stays null. Sprites are read for their header only; they do not collide.
pub(crate) fn load_model<S: EntityStore>(e: &mut Engine<S>, path: &str) -> (Option<ModelRef>, Option<crate::ModelMeta>) {
    let lower = path.to_ascii_lowercase();
    if let Some(n) = lower.strip_prefix('*') {
        let found = n.parse::<usize>().ok().filter(|&n| e.world.as_ref().is_some_and(|w| n < w.map.bsp.models.len()));
        return match found {
            Some(n) => (Some(ModelRef::Brush(n)), Some((ModelKind::Brush, 2, None))),
            None => (None, None),
        };
    }
    if lower.ends_with(".mdl") {
        let (model, file) = match e.preloaded.iter().position(|(k, _)| k.eq_ignore_ascii_case(path)) {
            Some(k) => (Some(e.preloaded[k].1.clone()), None),
            None => {
                let file = e.resources.load(path);
                (file.as_deref().and_then(|b| StudioModel::parse(b).ok()), file)
            }
        };
        let Some(m) = model else {
            e.messages.push(format!("model {path} could not be loaded"));
            return (None, None);
        };
        let Some(w) = e.world.as_mut() else { return (None, None) };
        let (flags, frames) = (m.flags, m.body_variations);
        w.studio.models.push(m);
        w.studio.names.push(path.to_owned());
        let id = (w.studio.models.len() - 1) as u32;
        // The bone source sees the model as the C game sees its `model_t` (G3): by path, with the file's bytes.
        e.bones.model_registered(id, path, file.as_deref());
        return (Some(ModelRef::Studio(StudioRef { id, flags })), Some((ModelKind::Studio, frames, None)));
    }
    if lower.ends_with(".spr") {
        let header = e.resources.load(path).and_then(|b| sprite_header(&b));
        return (Some(ModelRef::Other), header.map(|(n, bounds)| (ModelKind::Sprite, n, Some(bounds))));
    }
    (Some(ModelRef::Other), None)
}

/// A sprite's frame count and bounds from its header (`Mod_LoadSpriteModel`, `mod_sprite.c:240-295`; `sprite.h`):
/// `bounds[2]` (width, height) at byte 16 and `numframes` at byte 24 of a Quake or 32-bit sprite (versions 1 and 32,
/// `dsprite_q1_t`), at bytes 20 and 28 of a Half-Life sprite (version 2, `dsprite_hl_t`); the model's box is half the
/// width across and half the height up and down. `None` for anything the engine would not load: another ident or
/// version, a short header, or no frames (C then leaves the box empty).
pub(crate) fn sprite_header(b: &[u8]) -> Option<(i32, (Vec3, Vec3))> {
    let word = |at: usize| Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    if b.get(..4)? != b"IDSP" {
        return None;
    }
    let (bounds, n) = match word(4)? {
        1 | 32 if b.len() >= 36 => (16, word(24)?),
        2 if b.len() >= 40 => (20, word(28)?),
        _ => return None,
    };
    if n <= 0 {
        return None;
    }
    let (w, h) = (word(bounds)? as f32 * 0.5, word(bounds + 4)? as f32 * 0.5);
    Some((n, ([-w, -w, -h], [w, w, h])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_data_validation() {
        let mut m = MemResources::default();
        assert!(matches!(validate_game_data(&m), Err(GameDataError::Missing { file: "sound/materials.txt", .. })));
        m.files.insert("sound/materials.txt".into(), b"// comment only\n".to_vec());
        assert_eq!(validate_game_data(&m), Err(GameDataError::EmptyMaterials));
        m.files.insert("sound/materials.txt".into(), b"// types\nM metal1\nC concrete\n".to_vec());
        assert!(matches!(validate_game_data(&m), Err(GameDataError::Missing { file: "delta.lst", .. })));
        m.files.insert("delta.lst".into(), b"x".to_vec());
        m.files.insert("models/player.mdl".into(), b"IDST".to_vec());
        assert!(validate_game_data(&m).is_ok());
    }

    #[test]
    fn wad_names() {
        let mut d = b"WAD3".to_vec();
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&12u32.to_le_bytes());
        let mut e = [0u8; 32];
        e[16..21].copy_from_slice(b"CRATE");
        d.extend_from_slice(&e);
        assert_eq!(wad_lump_names(&d), vec!["crate".to_owned()]);
        assert!(wad_lump_names(b"WAD3").is_empty());
    }

    #[test]
    fn sprite_headers() {
        let mut hl = b"IDSP".to_vec();
        hl.extend_from_slice(&2i32.to_le_bytes());
        hl.resize(40, 0);
        hl[20..24].copy_from_slice(&64i32.to_le_bytes());
        hl[24..28].copy_from_slice(&30i32.to_le_bytes());
        hl[28..32].copy_from_slice(&7i32.to_le_bytes());
        assert_eq!(sprite_header(&hl), Some((7, ([-32.0, -32.0, -15.0], [32.0, 32.0, 15.0]))));
        let mut q1 = b"IDSP".to_vec();
        q1.extend_from_slice(&1i32.to_le_bytes());
        q1.resize(36, 0);
        q1[16..20].copy_from_slice(&9i32.to_le_bytes());
        q1[24..28].copy_from_slice(&3i32.to_le_bytes());
        assert_eq!(sprite_header(&q1), Some((3, ([-4.5, -4.5, 0.0], [4.5, 4.5, 0.0]))));
        assert_eq!(sprite_header(&hl[..39]), None, "short header");
        hl[28..32].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(sprite_header(&hl), None, "no frames");
        assert_eq!(sprite_header(b"IDST\x02\0\0\0"), None, "not a sprite");
    }
}
