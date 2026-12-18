// SPDX-License-Identifier: GPL-3.0-or-later
//! Game files from a directory: the game-data root holds `cstrike/` and `valve/`, and a game path is looked up in
//! `cstrike` first, then `valve`, as the engine's search paths order them for `-game cstrike` (the mod's folder
//! before the base game's). Lookups ignore case per path component when the exact name is missing, as the
//! engine's file system does on case-sensitive systems.
//!
//! A path that could leave the root (absolute, `..`, a drive letter) is refused, so a client-provided name can
//! never reach outside it.

use std::path::{Path, PathBuf};

use csrs_engine::{validate_game_data, GameDataError, Resources};

/// The search folders under the root, in order.
pub const SEARCH: [&str; 2] = ["cstrike", "valve"];

#[derive(Clone, Debug)]
pub struct DirResources {
    root: PathBuf,
    /// A folder searched before the root's: the C server's own writable `cstrike/` (its working directory), which
    /// Xash searches before the read-only `-rodir` data. The CSJS image keeps `server.cfg` and `mapcycle.txt` there.
    game_dir: Option<PathBuf>,
}

/// Why a root was refused.
#[derive(Debug)]
pub enum RootError {
    /// Not a directory, or one of the search folders is missing.
    Layout(String),
    Content(GameDataError),
}

impl std::fmt::Display for RootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RootError::Layout(s) => write!(f, "game data root: {s}"),
            RootError::Content(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RootError {}

impl DirResources {
    /// Opens a root after checking it: both search folders exist, and the files every Counter-Strike server needs
    /// load from it ([`validate_game_data`]: `sound/materials.txt` with texture types, `delta.lst`,
    /// `models/player.mdl`). A root pointing at `cstrike/` itself is the usual mistake, and is named as such.
    pub fn open(root: &Path) -> Result<DirResources, RootError> {
        if !root.is_dir() {
            return Err(RootError::Layout("not a directory".into()));
        }
        for s in SEARCH {
            if !root.join(s).is_dir() {
                let hint = if root.join("liblist.gam").is_file() || root.join("delta.lst").is_file() { " (this looks like a game folder: give its parent)" } else { "" };
                return Err(RootError::Layout(format!("no {s}/ folder{hint}")));
            }
        }
        let r = DirResources { root: root.to_owned(), game_dir: None };
        validate_game_data(&r).map_err(RootError::Content)?;
        Ok(r)
    }

    /// The game folder's settings the engine uses, read as the C file system reads them (`FS_ParseGameInfo`,
    /// `filesystem/gameinfo.c:629-700`): `cstrike/gameinfo.txt` if it parses, else `cstrike/liblist.gam`, else the
    /// defaults. The C engine also rewrites a newer `liblist.gam` into `gameinfo.txt`; a host never writes into the
    /// root, so that step is left out (the newer file then only wins when `gameinfo.txt` is absent).
    pub fn game_info(&self) -> GameInfo {
        let dir = self.root.join(SEARCH[0]);
        let read = |name: &str| resolve(&dir, name).and_then(|p| std::fs::read(p).ok());
        match (read("gameinfo.txt"), read("liblist.gam")) {
            (Some(t), _) => GameInfo::parse(&t, true),
            (None, Some(t)) => GameInfo::parse(&t, false),
            (None, None) => GameInfo::default(),
        }
    }

    /// Searches `dir` first, before the root's folders ([`DirResources::game_dir`]).
    pub fn with_game_dir(mut self, dir: &Path) -> Self {
        self.game_dir = Some(dir.to_owned());
        self
    }

    fn dirs(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.game_dir.iter().cloned().chain(SEARCH.iter().map(|s| self.root.join(s)))
    }

    fn find(&self, path: &str) -> Option<PathBuf> {
        let path = game_path(path)?;
        self.dirs().find_map(|d| resolve(&d, &path))
    }

    /// The file in every search directory that has it, in search order.
    fn find_all(&self, path: &str) -> Vec<PathBuf> {
        let Some(path) = game_path(path) else { return Vec::new() };
        self.dirs().filter_map(|d| resolve(&d, &path)).collect()
    }
}

/// A game path with `/` separators, or `None` for one that could leave the root.
fn game_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let bad = path.is_empty() || path.starts_with('/') || path.contains(':') || path.split('/').any(|c| c == ".." || c == ".");
    (!bad).then_some(path)
}

/// `base/path`, exact or ignoring case per component.
fn resolve(base: &Path, path: &str) -> Option<PathBuf> {
    let exact = base.join(path);
    if exact.is_file() {
        return Some(exact);
    }
    let mut at = base.to_owned();
    let parts: Vec<&str> = path.split('/').filter(|c| !c.is_empty()).collect();
    for (k, part) in parts.iter().enumerate() {
        let direct = at.join(part);
        let next = if direct.exists() {
            direct
        } else {
            let found = std::fs::read_dir(&at).ok()?.flatten().find(|d| d.file_name().to_string_lossy().eq_ignore_ascii_case(part))?;
            found.path()
        };
        if k + 1 < parts.len() && !next.is_dir() {
            return None;
        }
        at = next;
    }
    at.is_file().then_some(at)
}

/// What the engine takes from the game's `gameinfo.txt` or `liblist.gam`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameInfo {
    /// `GI->max_edicts`: `max_edicts` in `gameinfo.txt`, `edicts` in `liblist.gam`, bounded to
    /// `MIN_EDICTS..=MAX_EDICTS` (64..=8192, `protocol.h:116-121`); `DEFAULT_MAX_EDICTS` 1200 when absent.
    pub max_edicts: usize,
}

impl Default for GameInfo {
    fn default() -> Self {
        GameInfo { max_edicts: 1200 }
    }
}

impl GameInfo {
    /// `FS_ParseGenericGameInfo` (`gameinfo.c:223-500`) for the keys the engine uses: tokens read with the engine's
    /// own tokenizer (`COM_ParseFile`, no flags), keys matched without case, each key's value the next token.
    pub fn parse(text: &[u8], is_gameinfo: bool) -> GameInfo {
        use csrs_text::parse::{parse_file, Flags};
        let mut g = GameInfo::default();
        let key = if is_gameinfo { "max_edicts" } else { "edicts" };
        let mut pos = 0;
        loop {
            let t = parse_file(text, pos, 1024, Flags::NONE);
            let Some(next) = t.next else { break };
            pos = next;
            if t.token.text.eq_ignore_ascii_case(key.as_bytes()) {
                let v = parse_file(text, pos, 1024, Flags::NONE);
                let Some(next) = v.next else { break };
                pos = next;
                // `Q_atoi`: a leading number, 0 when none.
                let s = String::from_utf8_lossy(&v.token.text);
                let digits: String = s.trim_start().chars().enumerate().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-')).map(|(_, c)| c).collect();
                g.max_edicts = digits.parse::<i64>().unwrap_or(0).clamp(64, 8192) as usize;
            }
        }
        g
    }
}

impl Resources for DirResources {
    fn load(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.find(path)?).ok()
    }
    fn size(&self, path: &str) -> Option<u64> {
        std::fs::metadata(self.find(path)?).ok().map(|m| m.len())
    }
    /// The game folder only (`FS_LoadDirectFile("cstrike/<path>")`, which opens the path as given).
    fn load_config(&self, path: &str) -> Option<Vec<u8>> {
        let dir = self.game_dir.as_ref()?;
        std::fs::read(dir.join(game_path(path)?)).ok()
    }
    fn describe(&self) -> String {
        if self.game_dir.is_some() { "game folder, then game data directory (cstrike, then valve)".into() } else { "game data directory (cstrike, then valve)".into() }
    }
    fn load_all(&self, path: &str) -> Vec<Vec<u8>> {
        self.find_all(path).into_iter().filter_map(|p| std::fs::read(p).ok()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_info_keys_and_bounds() {
        assert_eq!(GameInfo::parse(b"game \"Counter-Strike\"\nedicts\t\"1800\"\n", false).max_edicts, 1800);
        // Each file has its own key name; the other's is ignored.
        assert_eq!(GameInfo::parse(b"edicts \"1800\"", true).max_edicts, 1200);
        assert_eq!(GameInfo::parse(b"// comment\nMAX_EDICTS \"2048\"", true).max_edicts, 2048);
        assert_eq!(GameInfo::parse(b"max_edicts 9000", true).max_edicts, 8192);
        assert_eq!(GameInfo::parse(b"max_edicts \"x\"", true).max_edicts, 64);
        assert_eq!(GameInfo::parse(b"max_edicts", true).max_edicts, 1200);
    }

    fn tree(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("csrs-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for s in ["cstrike/sound", "cstrike/models", "valve/models/player"] {
            std::fs::create_dir_all(d.join(s)).unwrap();
        }
        d
    }

    #[test]
    fn roots_are_checked_and_paths_resolve_in_search_order() {
        let d = tree("roots");
        assert!(matches!(DirResources::open(&d), Err(RootError::Content(GameDataError::Missing { file: "sound/materials.txt", .. }))));
        std::fs::write(d.join("cstrike/sound/materials.txt"), b"C concrete\n").unwrap();
        std::fs::write(d.join("cstrike/delta.lst"), b"x").unwrap();
        assert!(matches!(DirResources::open(&d), Err(RootError::Content(GameDataError::Missing { file: "models/player.mdl", .. }))));
        std::fs::write(d.join("valve/models/player.mdl"), b"IDST").unwrap();
        std::fs::write(d.join("valve/models/player/GIGN.mdl"), b"base").unwrap();
        let r = DirResources::open(&d).expect("valid root");
        assert_eq!(r.load("models/player.mdl").as_deref(), Some(&b"IDST"[..]));
        assert_eq!(r.size("models/player.mdl"), Some(4));
        // Case ignored per component when the exact name is missing.
        assert_eq!(r.load("models/player/gign.mdl").as_deref(), Some(&b"base"[..]));
        // The mod's folder wins.
        std::fs::write(d.join("cstrike/models/player.mdl"), b"IDST cs").unwrap();
        assert_eq!(r.load("models/player.mdl").as_deref(), Some(&b"IDST cs"[..]));
        for bad in ["../x", "/etc/passwd", "c:/x", "models/../../x", "./delta.lst"] {
            assert_eq!(r.load(bad), None, "{bad}");
        }
        // The usual mistake: the game folder itself as the root.
        assert!(matches!(DirResources::open(&d.join("cstrike")), Err(RootError::Layout(_))));
        // A game folder searched first (the C server's own `cstrike/` before `-rodir`).
        let g = d.join("own");
        std::fs::create_dir_all(&g).unwrap();
        std::fs::write(g.join("mapcycle.txt"), b"de_inferno\n").unwrap();
        let r = DirResources::open(&d).expect("valid root").with_game_dir(&g);
        assert_eq!(r.load("mapcycle.txt").as_deref(), Some(&b"de_inferno\n"[..]));
        assert_eq!(r.load("models/player.mdl").as_deref(), Some(&b"IDST cs"[..]), "the rest from the root");
        assert_eq!(r.load_all("mapcycle.txt").len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
