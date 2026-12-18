// SPDX-License-Identifier: GPL-3.0-or-later
//! Which game files belong in the browser asset set, and how they are named.
//!
//! The rules reproduce the CSJS packer (`scripts/prepare-assets.py` in the CSJS
//! repo) so a manifest lists exactly the files `valve.zip` would contain, and
//! [`validate`] reproduces the browser loader's path check (`assets.ts:41-44`).

/// Game directories copied from a Half-Life install, in packer order.
pub const GAME_DIRS: [&str; 2] = ["valve", "cstrike"];

/// First-level directories whose files may be shipped.
pub const ASSET_DIRS: [&str; 10] =
    ["detail", "events", "gfx", "maps", "media", "models", "overviews", "resource", "sound", "sprites"];

/// Allowed extensions inside [`ASSET_DIRS`] (lowercase, with the dot).
pub const ASSET_TYPES: [&str; 23] = [
    ".bmp", ".bsp", ".dds", ".fnt", ".jpg", ".jpeg", ".lmp", ".lst", ".mdl", ".mp3", ".nav", ".ogg", ".pcx",
    ".png", ".res", ".sc", ".spr", ".tga", ".ttf", ".txt", ".vdf", ".wad", ".wav",
];

/// Files allowed directly in a game directory (besides `*.wad`).
pub const ROOT_FILES: [&str; 7] =
    ["autobuy.txt", "commandmenu.txt", "delta.lst", "gameinfo.txt", "liblist.gam", "rebuy.txt", "titles.txt"];

/// The packer renames these fonts (after lowercasing) to the case the engine opens.
pub const FONT_NAMES: [(&str, &str); 2] = [("firasans-regular.ttf", "FiraSans-Regular.ttf"), ("tahoma.ttf", "tahoma.ttf")];

/// Files the packer and the loader require.
pub const REQUIRED: [&str; 2] = ["valve/gfx.wad", "cstrike/liblist.gam"];

/// A path part the packer skips: hidden, or containing `\`, a control
/// character, DEL, `?`, `#` or `:`.
fn is_skipped_part(part: &str) -> bool {
    part.starts_with('.') || part.chars().any(|c| c == '\\' || c < '\x20' || c == '\x7f' || matches!(c, '?' | '#' | ':'))
}

/// Python's `PurePath.suffix`: the last `.xyz` of the name, empty for `a`, `.a` or `a.`.
pub fn suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

/// Maps one file, given as its path parts relative to a game directory, to its
/// asset name (`<game>/<lowercase parts>`), or `None` if the packer would skip it.
pub fn asset_name(game: &str, parts: &[&str]) -> Option<String> {
    let last = parts.last()?;
    let extension = suffix(last).to_lowercase();
    let mut lower: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
    if lower.iter().any(|p| is_skipped_part(p)) {
        return None;
    }
    if lower.len() == 1 {
        if !ROOT_FILES.contains(&lower[0].as_str()) && extension != ".wad" {
            return None;
        }
    } else if !ASSET_DIRS.contains(&lower[0].as_str()) || !ASSET_TYPES.contains(&extension.as_str()) {
        return None;
    }
    if lower.len() == 3 && lower[0] == "gfx" && lower[1] == "fonts" {
        if let Some((_, renamed)) = FONT_NAMES.iter().find(|(from, _)| *from == lower[2]) {
            lower[2] = (*renamed).to_string();
        }
    }
    Some(format!("{game}/{}", lower.join("/")))
}

/// The browser loader's check for one archive path (`assets.ts:41-44`): under
/// `valve/` or `cstrike/`, no `\`, `:`, control character or DEL, and no empty
/// or hidden path part. (Case-insensitive uniqueness is checked by the caller.)
pub fn validate(path: &str) -> Result<(), String> {
    if !(path.starts_with("valve/") || path.starts_with("cstrike/")) {
        return Err(format!("not under valve/ or cstrike/: {path:?}"));
    }
    if path.chars().any(|c| c == '\\' || c == ':' || c < '\x20' || c == '\x7f') {
        return Err(format!("forbidden character: {path:?}"));
    }
    if path.split('/').any(|part| part.is_empty() || part.starts_with('.')) {
        return Err(format!("empty or hidden path part: {path:?}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_matches_python() {
        assert_eq!(suffix("a.WAV"), ".WAV");
        assert_eq!(suffix("a.tar.gz"), ".gz");
        assert_eq!(suffix("noext"), "");
        assert_eq!(suffix(".hidden"), "");
        assert_eq!(suffix("trailing."), "");
    }

    #[test]
    fn root_files_and_wads() {
        assert_eq!(asset_name("cstrike", &["LibList.gam"]).as_deref(), Some("cstrike/liblist.gam"));
        assert_eq!(asset_name("valve", &["HalfLife.WAD"]).as_deref(), Some("valve/halflife.wad"));
        assert_eq!(asset_name("cstrike", &["server.cfg"]), None);
        assert_eq!(asset_name("cstrike", &["readme.txt"]), None);
    }

    #[test]
    fn asset_dirs_and_types() {
        assert_eq!(asset_name("cstrike", &["Sound", "Weapons", "AK47-1.WAV"]).as_deref(), Some("cstrike/sound/weapons/ak47-1.wav"));
        assert_eq!(asset_name("cstrike", &["dlls", "mp.so"]), None);
        assert_eq!(asset_name("cstrike", &["maps", "de_x.cfg"]), None);
        assert_eq!(asset_name("cstrike", &["maps", ".git", "x.bsp"]), None);
        assert_eq!(asset_name("cstrike", &["maps", "a#b.bsp"]), None);
        assert_eq!(asset_name("cstrike", &["maps", "a\u{1}.bsp"]), None);
    }

    #[test]
    fn fonts_are_renamed() {
        assert_eq!(asset_name("cstrike", &["gfx", "fonts", "FIRASANS-REGULAR.TTF"]).as_deref(), Some("cstrike/gfx/fonts/FiraSans-Regular.ttf"));
        assert_eq!(asset_name("cstrike", &["gfx", "fonts", "other.ttf"]).as_deref(), Some("cstrike/gfx/fonts/other.ttf"));
        assert_eq!(asset_name("cstrike", &["gfx", "fonts", "x", "firasans-regular.ttf"]).as_deref(), Some("cstrike/gfx/fonts/x/firasans-regular.ttf"));
    }

    #[test]
    fn validate_matches_loader() {
        assert!(validate("valve/gfx.wad").is_ok());
        assert!(validate("cstrike/gfx/fonts/FiraSans-Regular.ttf").is_ok());
        assert!(validate("other/gfx.wad").is_err());
        assert!(validate("valve//gfx.wad").is_err());
        assert!(validate("valve/.x/gfx.wad").is_err());
        assert!(validate("valve/a:b").is_err());
        assert!(validate("valve/a\\b").is_err());
        assert!(validate("valve/a\u{7f}").is_err());
    }
}
