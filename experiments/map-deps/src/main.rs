// SPDX-License-Identifier: GPL-3.0-or-later
//! Throwaway experiment: list the files a GoldSrc map depends on, statically,
//! from the BSP alone plus the game directories. Written from the file-format
//! facts in docs/assets.md, not translated from engine code. Prints only file
//! names, sizes and counts, never file contents.
//!
//! usage: map-deps <game-data-root> <map>   (searches cstrike/ then valve/)
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::{env, fs, path::Path};

fn le(b: &[u8], o: usize) -> u32 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) }
fn cstr(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).to_ascii_lowercase()
}

/// Entity lump: `{ "key" "value" ... }` blocks.
fn entities(text: &str) -> Vec<Vec<(String, String)>> {
    let (mut out, mut cur, mut toks) = (vec![], vec![], vec![]);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => cur = vec![],
            '}' => { out.push(std::mem::take(&mut cur)); }
            '"' => {
                let s: String = chars.by_ref().take_while(|&c| c != '"').collect();
                toks.push(s);
                if toks.len() == 2 { let v = toks.pop().unwrap(); let k = toks.pop().unwrap(); cur.push((k.to_ascii_lowercase(), v)); }
            }
            _ => {}
        }
    }
    out
}

/// Texture names in a WAD3 directory.
fn wad_names(path: &Path) -> Option<BTreeSet<String>> {
    let b = fs::read(path).ok()?;
    if b.len() < 12 || &b[0..4] != b"WAD3" { return None; }
    let (n, ofs) = (le(&b, 4) as usize, le(&b, 8) as usize);
    Some((0..n).filter_map(|i| b.get(ofs + i * 32 + 16..ofs + i * 32 + 32)).map(cstr).collect())
}

fn main() {
    let a: Vec<String> = env::args().collect();
    let (root, map) = (Path::new(&a[1]), a[2].as_str());
    let find = |rel: &str| -> Option<(String, u64)> {
        let rel = rel.replace('\\', "/").to_ascii_lowercase();
        ["cstrike", "valve"].iter().find_map(|g| {
            let p = root.join(g).join(&rel);
            fs::metadata(&p).ok().filter(|m| m.is_file()).map(|m| (format!("{g}/{rel}"), m.len()))
        })
    };
    let bsp_rel = format!("maps/{map}.bsp");
    let b = fs::read(root.join("cstrike").join(&bsp_rel)).expect("bsp");
    let lump = |i: usize| { let (o, l) = (le(&b, 4 + i * 8) as usize, le(&b, 8 + i * 8) as usize); &b[o..o + l] };
    assert_eq!(le(&b, 0), 30, "BSP30 only");

    // reason -> files
    let mut deps: BTreeMap<String, (u64, BTreeSet<&str>)> = BTreeMap::new();
    let mut missing: BTreeMap<String, &str> = BTreeMap::new();
    let add = |rel: &str, why: &'static str, deps: &mut BTreeMap<String, (u64, BTreeSet<&str>)>, missing: &mut BTreeMap<String, &str>| {
        match find(rel) { Some((p, s)) => { deps.entry(p).or_insert((s, BTreeSet::new())).1.insert(why); }
                          None => { missing.insert(rel.to_ascii_lowercase(), why); } }
    };
    add(&bsp_rel, "world", &mut deps, &mut missing);

    // 1. textures: miptex with offsets[0] == 0 live in an external WAD
    let tex = lump(2);
    let n = le(tex, 0) as usize;
    let (mut external, mut embedded) = (BTreeSet::new(), 0);
    for i in 0..n {
        let o = le(tex, 4 + i * 4) as i32;
        if o < 0 { continue; }
        let m = &tex[o as usize..];
        if le(m, 24) == 0 { external.insert(cstr(&m[..16])); } else { embedded += 1; }
    }

    // 2. entity lump
    let ents = entities(&String::from_utf8_lossy(lump(0)));
    let world = ents.first().cloned().unwrap_or_default();
    let get = |k: &str| world.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone());
    let wads: Vec<String> = get("wad").unwrap_or_default().split(';').filter(|s| !s.is_empty())
        .map(|w| w.replace('\\', "/").rsplit('/').next().unwrap().to_ascii_lowercase()).collect();
    let mut tex_home: HashMap<String, String> = HashMap::new();
    for w in &wads {
        if let Some((p, _)) = find(w) {
            for t in wad_names(&root.join(&p)).unwrap_or_default() { tex_home.entry(t).or_insert(w.clone()); }
        }
    }
    let mut used_wads = BTreeSet::new();
    let mut unresolved = 0;
    for t in &external { match tex_home.get(t) { Some(w) => { used_wads.insert(w.clone()); } None => unresolved += 1 } }
    for w in &used_wads { add(w, "wad(texture)", &mut deps, &mut missing); }
    if let Some(sky) = get("skyname") {
        for s in ["rt", "bk", "lf", "ft", "up", "dn"] {
            let r = format!("gfx/env/{sky}{s}");
            if find(&format!("{r}.tga")).is_some() { add(&format!("{r}.tga"), "sky", &mut deps, &mut missing); }
            else { add(&format!("{r}.bmp"), "sky", &mut deps, &mut missing); }
        }
    }
    for e in &ents {
        for (_, v) in e {
            let v = v.replace('\\', "/").to_ascii_lowercase();
            let ext = v.rsplit('.').next().unwrap_or("");
            match ext {
                "mdl" | "spr" if !v.starts_with('*') => add(&v, "entity", &mut deps, &mut missing),
                "wav" => add(&format!("sound/{}", v.trim_start_matches('!')), "entity", &mut deps, &mut missing),
                _ => {}
            }
        }
    }

    // 3. side files keyed by map name
    if let Some((p, _)) = find(&format!("maps/{map}.res")) {
        add(&format!("maps/{map}.res"), "res", &mut deps, &mut missing);
        for line in fs::read_to_string(root.join(&p)).unwrap_or_default().lines() {
            let l = line.split("//").next().unwrap().trim();
            if !l.is_empty() { add(l, "res-entry", &mut deps, &mut missing); }
        }
    }
    for side in [format!("maps/{map}.txt"), format!("maps/{map}_detail.txt"), format!("overviews/{map}.txt"), format!("overviews/{map}.bmp"), format!("maps/{map}.nav")] {
        if find(&side).is_some() { add(&side, "map-side-file", &mut deps, &mut missing); }
    }

    let total: u64 = deps.values().map(|(s, _)| s).sum();
    for (p, (s, why)) in &deps { println!("{p}\t{s}\t{}", why.iter().copied().collect::<Vec<_>>().join(",")); }
    for (p, why) in &missing { println!("MISSING\t{p}\t{why}"); }
    eprintln!("map={map} entities={} miptex={n} embedded={embedded} external={} unresolved_external={unresolved} wads_listed={} wads_used={} files={} bytes={total} missing={}",
        ents.len(), external.len(), wads.len(), used_wads.len(), deps.len(), missing.len());
}
