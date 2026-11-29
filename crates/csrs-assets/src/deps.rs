// SPDX-License-Identifier: GPL-3.0-or-later
//! `deps`: the files a map names statically, from its BSP and side files
//! (design in `docs/assets.md` section 2). This finds used WADs exactly, plus
//! sky images, explicit entity paths, the `.res` list and side files. It cannot
//! see precaches the game library makes in code (gibs, debris and door sounds);
//! `trace` (A0.3) adds those.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::bsp::{self, Bsp, BspError};
use crate::scan::Index;
use crate::wad;

/// Search order for relative game paths: the mod directory, then the base game.
pub const SEARCH: [&str; 2] = ["cstrike", "valve"];
const SKY_SIDES: [&str; 6] = ["rt", "bk", "lf", "ft", "up", "dn"];

/// Why a file is in the set. Ordered for stable output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    World,
    Wad,
    Sky,
    Entity,
    Res,
    ResEntry,
    SideFile,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::World => "world",
            Reason::Wad => "wad",
            Reason::Sky => "sky",
            Reason::Entity => "entity",
            Reason::Res => "res",
            Reason::ResEntry => "res-entry",
            Reason::SideFile => "side-file",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dep {
    pub size: u64,
    pub reasons: BTreeSet<Reason>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub entities: usize,
    pub textures: usize,
    pub embedded: usize,
    pub external: usize,
    /// External textures found in none of the listed WADs.
    pub unresolved: BTreeSet<String>,
    pub wads_listed: Vec<String>,
    pub wads_used: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deps {
    pub map: String,
    /// Asset name -> size and reasons.
    pub files: BTreeMap<String, Dep>,
    /// Game-relative paths the map names that are not shippable files in the index.
    pub missing: BTreeMap<String, BTreeSet<Reason>>,
    pub stats: Stats,
}

impl Deps {
    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|d| d.size).sum()
    }

    /// Tab-separated lines: `<asset>\t<size>\t<reasons>`, then `MISSING\t<path>\t<reasons>`.
    pub fn to_tsv(&self) -> String {
        let join = |r: &BTreeSet<Reason>| r.iter().map(|r| r.as_str()).collect::<Vec<_>>().join(",");
        let mut out = String::new();
        for (name, dep) in &self.files {
            out += &format!("{name}\t{}\t{}\n", dep.size, join(&dep.reasons));
        }
        for (path, reasons) in &self.missing {
            out += &format!("MISSING\t{path}\t{}\n", join(reasons));
        }
        out
    }

    pub fn summary(&self) -> String {
        let s = &self.stats;
        format!(
            "map={} entities={} textures={} embedded={} external={} unresolved={} wads_listed={} wads_used={} files={} bytes={} missing={}",
            self.map,
            s.entities,
            s.textures,
            s.embedded,
            s.external,
            s.unresolved.len(),
            s.wads_listed.len(),
            s.wads_used.len(),
            self.files.len(),
            self.total_bytes(),
            self.missing.len()
        )
    }
}

#[derive(Debug)]
pub enum DepsError {
    BadMapName(String),
    NoMap(String),
    Io(PathBuf, io::Error),
    Bsp(String, BspError),
}

impl fmt::Display for DepsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DepsError::BadMapName(m) => write!(f, "invalid map name {m:?}"),
            DepsError::NoMap(m) => write!(f, "map not found: maps/{m}.bsp"),
            DepsError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            DepsError::Bsp(name, e) => write!(f, "{name}: {e}"),
        }
    }
}

impl std::error::Error for DepsError {}

/// Normalizes a path written in a map or `.res` file: `\` to `/`, lowercase,
/// no leading `/`. Returns `None` for paths that could escape the game directory.
pub fn normalize(path: &str) -> Option<String> {
    let p = path.trim().replace('\\', "/").to_ascii_lowercase();
    let p = p.trim_start_matches('/');
    if p.is_empty() || p.split('/').any(|part| part.is_empty() || part == "." || part == "..") || p.contains(':') {
        return None;
    }
    Some(p.to_string())
}

struct Collector<'a> {
    index: &'a Index,
    files: BTreeMap<String, Dep>,
    missing: BTreeMap<String, BTreeSet<Reason>>,
}

impl Collector<'_> {
    /// Resolves a game-relative path in [`SEARCH`] order.
    fn find(&self, rel: &str) -> Option<(String, PathBuf, u64)> {
        SEARCH.iter().find_map(|g| self.index.get(&format!("{g}/{rel}"))).map(|(n, p, s)| (n.to_string(), p.to_path_buf(), s))
    }

    /// Adds `rel` if it exists; otherwise records it as missing.
    fn add(&mut self, rel: &str, why: Reason) -> Option<PathBuf> {
        match self.find(rel) {
            Some((name, path, size)) => {
                self.files.entry(name).or_insert(Dep { size, reasons: BTreeSet::new() }).reasons.insert(why);
                Some(path)
            }
            None => {
                self.missing.entry(rel.to_string()).or_default().insert(why);
                None
            }
        }
    }

    /// Adds `rel` only if it exists (optional files).
    fn add_if_present(&mut self, rel: &str, why: Reason) -> Option<PathBuf> {
        self.find(rel).is_some().then(|| self.add(rel, why)).flatten()
    }
}

fn read(path: &PathBuf) -> Result<Vec<u8>, DepsError> {
    fs::read(path).map_err(|e| DepsError::Io(path.clone(), e))
}

/// Checks a bare map name (such as `de_dust2`) and returns it lowercased.
/// Allowed: ASCII letters, digits, `_`, `-` and `.`, not starting with `.` or `-`.
pub fn map_name(map: &str) -> Result<String, DepsError> {
    let map = map.to_ascii_lowercase();
    if map.is_empty()
        || !map.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        || map.starts_with(['.', '-'])
    {
        return Err(DepsError::BadMapName(map));
    }
    Ok(map)
}

/// Static dependencies of `map` (a bare name such as `de_dust2`).
pub fn deps(index: &Index, map: &str) -> Result<Deps, DepsError> {
    let map = map_name(map)?;
    let mut c = Collector { index, files: BTreeMap::new(), missing: BTreeMap::new() };
    let mut stats = Stats::default();

    let bsp_rel = format!("maps/{map}.bsp");
    let bsp_path = c.find(&bsp_rel).ok_or_else(|| DepsError::NoMap(map.clone()))?.1;
    c.add(&bsp_rel, Reason::World);
    let data = read(&bsp_path)?;
    let bsp = Bsp::parse(&data).map_err(|e| DepsError::Bsp(bsp_rel.clone(), e))?;
    let entities = bsp.entities().map_err(|e| DepsError::Bsp(bsp_rel.clone(), e))?;
    let textures = bsp.textures().map_err(|e| DepsError::Bsp(bsp_rel.clone(), e))?;
    stats.entities = entities.len();
    stats.textures = textures.len();
    let external: BTreeSet<String> = textures.iter().filter(|t| t.external).map(|t| t.name.clone()).collect();
    stats.embedded = textures.iter().filter(|t| !t.external).count();
    stats.external = external.len();

    // 1. WADs: the worldspawn `wad` key lists them (full paths from the mapper's
    //    machine; only the base name counts). Keep the ones that hold an external texture.
    let world = entities.first().cloned().unwrap_or_default();
    stats.wads_listed = bsp::value(&world, "wad")
        .unwrap_or_default()
        .split(';')
        .filter_map(|w| normalize(w.rsplit(['/', '\\']).next()?))
        .collect();
    let mut home: HashMap<String, String> = HashMap::new();
    for w in &stats.wads_listed {
        if let Some((_, path, _)) = c.find(w) {
            for name in wad::names(&read(&path)?).unwrap_or_default() {
                home.entry(name).or_insert_with(|| w.clone());
            }
        }
    }
    for t in &external {
        match home.get(t) {
            Some(w) => {
                stats.wads_used.insert(w.clone());
            }
            None => {
                stats.unresolved.insert(t.clone());
            }
        }
    }
    for w in stats.wads_used.clone() {
        c.add(&w, Reason::Wad);
    }
    // A listed WAD that is absent may hold unresolved textures: report it.
    if !stats.unresolved.is_empty() {
        for w in stats.wads_listed.clone() {
            if c.find(&w).is_none() {
                c.add(&w, Reason::Wad);
            }
        }
    }

    // 2. Sky: six images, TGA preferred, BMP otherwise (client-only).
    if let Some(sky) = bsp::value(&world, "skyname").and_then(normalize) {
        for side in SKY_SIDES {
            let tga = format!("gfx/env/{sky}{side}.tga");
            if c.add_if_present(&tga, Reason::Sky).is_none() {
                c.add(&format!("gfx/env/{sky}{side}.bmp"), Reason::Sky);
            }
        }
    }

    // 3. Explicit paths in entity values. Inline brush models (`*N`) and
    //    sentence names (`!NAME`) are not files; `*` before a sound means streamed.
    for entity in &entities {
        for (_, v) in entity {
            if v.starts_with('!') {
                continue;
            }
            let Some(p) = normalize(v) else { continue };
            match crate::paths::suffix(&p) {
                ".mdl" | ".spr" if !p.starts_with('*') => {
                    c.add(&p, Reason::Entity);
                }
                ".wav" => {
                    let p = p.trim_start_matches('*');
                    let p = if p.starts_with("sound/") { p.to_string() } else { format!("sound/{p}") };
                    c.add(&p, Reason::Entity);
                }
                _ => {}
            }
        }
    }

    // 4. The mapper's resource list, one path per line, `//` comments.
    let res = format!("maps/{map}.res");
    if let Some(path) = c.add_if_present(&res, Reason::Res) {
        let text = String::from_utf8_lossy(&read(&path)?).into_owned();
        for line in text.lines() {
            let entry = line.split("//").next().unwrap_or("").trim().trim_matches('"');
            if let Some(p) = normalize(entry) {
                c.add(&p, Reason::ResEntry);
            }
        }
    }

    // 5. Optional side files keyed by the map name (client-only).
    for side in [
        format!("maps/{map}.txt"),
        format!("maps/{map}_detail.txt"),
        format!("maps/{map}.nav"),
        format!("overviews/{map}.txt"),
        format!("overviews/{map}.bmp"),
    ] {
        c.add_if_present(&side, Reason::SideFile);
    }

    Ok(Deps { map, files: c.files, missing: c.missing, stats })
}
