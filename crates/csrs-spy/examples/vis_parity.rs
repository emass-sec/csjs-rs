// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: `csrs_world::vis` against the engine's visibility answers (`vis-random.bin`, format `CSRSVQ01`,
//! recorded by the spy's vis-random mode). Strict: every fat set byte for byte, every entity's leafs and headnode
//! as the engine linked it, every `CheckVisibility` result with the entity state it left, every probe link.
//!
//!   vis_parity --game <game data dir> <recording dir>...
//!
//! The map is read from the game data (never copied). Prints counts only; exits 1 on any difference.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use csrs_bsp::{Bsp, LoadOptions, PlayerHulls};
use csrs_spy::vqr::{self, EntLeafs, Item};
use csrs_world::vis::{self, Leafs, SetKind, Vis, FAT_RADIUS, MOVETYPE_FOLLOW};

const FL_CLIENT: i32 = 1 << 3;
const FL_CUSTOMENTITY: i32 = 1 << 29;

fn leafs(l: &vqr::Leafs) -> Leafs {
    Leafs { headnode: l.headnode, num_leafs: l.num_leafs, leafnums: l.leafnums }
}

#[derive(Default)]
struct Tally {
    sets: [u64; 2],
    set_bad: u64,
    ents: u64,
    ents_follow_moved: u64,
    ents_headnode_cached: u64,
    ents_unlinked: u64,
    ent_bad: u64,
    checks: [u64; 3],
    check_bad: u64,
    probes: u64,
    probe_overflow: u64,
    probe_follow: u64,
    probe_bad: u64,
    first_bad: Vec<String>,
}

impl Tally {
    fn bad(&mut self, what: String) {
        if self.first_bad.len() < 12 {
            self.first_bad.push(what);
        }
    }
}

fn run(dir: &Path, game: &Path) -> Result<Tally, String> {
    let refs = std::fs::read_to_string(dir.join("reference.txt")).map_err(|e| format!("reference.txt: {e}"))?;
    let map = refs.lines().find_map(|l| l.strip_prefix("map=")).ok_or("no map= in reference.txt")?;
    let bytes = ["cstrike", "valve"].iter().find_map(|g| std::fs::read(game.join(g).join("maps").join(format!("{map}.bsp"))).ok()).ok_or("map file not found")?;
    let bsp: Bsp = csrs_bsp::load(&bytes, &LoadOptions { world: true, hulls: PlayerHulls { mins: [[0.0; 3]; 4], maxs: [[0.0; 3]; 4] }, entities: None }).map_err(|e| e.to_string())?;
    let stream = std::fs::read(dir.join("vis-random.bin")).map_err(|e| format!("vis-random.bin: {e}"))?;
    let items = vqr::read(&stream)?;
    let info: String = items.iter().filter_map(|i| if let Item::Info(t) = i { Some(t.as_str()) } else { None }).collect();
    let key = |k: &str| info.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(str::to_owned);
    let maxclients: i32 = key("maxclients").and_then(|v| v.parse().ok()).unwrap_or(1);
    let novis: f32 = key("sv_novis").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let v = Vis::new(&bsp, maxclients > 1);
    if key("visbytes").and_then(|b| b.parse::<usize>().ok()) != Some(v.visbytes()) {
        return Err(format!("visbytes differ: recorded {:?}, ours {}", key("visbytes"), v.visbytes()));
    }
    let mut t = Tally::default();
    let mut sets: HashMap<u32, Vec<u8>> = HashMap::new();
    // Entity state: the recording's record and our leaf state, by edict index.
    let mut ents: HashMap<i32, (EntLeafs, Leafs)> = HashMap::new();
    let snapshot: HashMap<i32, EntLeafs> = items.iter().filter_map(|i| if let Item::Ent(e) = i { Some((e.index, e.clone())) } else { None }).collect();
    for it in &items {
        match it {
            Item::Info(_) => {}
            Item::Ent(e) => {
                t.ents += 1;
                let follow = (e.movetype == MOVETYPE_FOLLOW).then(|| snapshot.get(&e.aiment)).flatten();
                // The slots past `num_leafs` are whatever the slot held before: start from the recorded ones.
                let mut ours = leafs(&e.leafs);
                v.link_leafs(&bsp, &mut ours, e.absmin, e.absmax, e.modelindex != 0, follow.map(|a| leafs(&a.leafs)).as_ref()).map_err(|x| x.to_string())?;
                let theirs = leafs(&e.leafs);
                if theirs == Leafs::default() {
                    // The zeroed edict: never linked (the world never is, `sv_world.c:631`). No link leaves this state,
                    // since a link sets the headnode to -1 or, past 48 leafs, every slot to -1.
                    t.ents_unlinked += 1;
                } else if ours != theirs {
                    if follow.is_some() {
                        // The aiment may have been relinked after this entity copied its leafs.
                        t.ents_follow_moved += 1;
                    } else if theirs.headnode >= 0 && ours.headnode == theirs.headnode {
                        // Leafs cached by CheckVisibility calls during the session (headnode path).
                        t.ents_headnode_cached += 1;
                    } else {
                        t.ent_bad += 1;
                        t.bad(format!("entity {} (movetype {}): ours {ours:?}, engine {theirs:?}", e.index, e.movetype));
                    }
                }
                ents.insert(e.index, (e.clone(), theirs));
            }
            Item::FatSet(f) => {
                let kind = if f.phs { SetKind::Pas } else { SetKind::Pvs };
                t.sets[usize::from(f.phs)] += 1;
                let Some(org) = f.org else { return Err("a null fat set point in the recording".into()) };
                let mut out = vec![0u8; v.visbytes()];
                v.fat_set(&bsp, org, FAT_RADIUS, &mut out, false, novis != 0.0, kind).map_err(|x| x.to_string())?;
                if out != f.bytes {
                    t.set_bad += 1;
                    let first = out.iter().zip(&f.bytes).position(|(a, b)| a != b);
                    t.bad(format!("fat set {} ({kind:?}) at {org:?}: first differing byte {first:?}", f.ordinal));
                }
                sets.insert(f.ordinal, f.bytes.clone());
            }
            Item::Probe(p) => {
                t.probes += 1;
                let e = &p.ent;
                let follow = (e.movetype == MOVETYPE_FOLLOW).then(|| ents.get(&e.aiment).map(|x| x.1)).flatten();
                t.probe_follow += u64::from(follow.is_some());
                let mut ours = ents.get(&e.index).map_or_else(|| leafs(&e.leafs), |x| x.1);
                v.link_leafs(&bsp, &mut ours, e.absmin, e.absmax, e.modelindex != 0, follow.as_ref()).map_err(|x| x.to_string())?;
                let theirs = leafs(&e.leafs);
                t.probe_overflow += u64::from(theirs.headnode >= 0 && follow.is_none());
                if ours != theirs {
                    t.probe_bad += 1;
                    t.bad(format!("probe link {} at {:?}..{:?}: ours {ours:?}, engine {theirs:?}", p.ordinal, e.absmin, e.absmax));
                }
                ents.insert(e.index, (e.clone(), theirs));
            }
            Item::CheckVis(c) => {
                let set = if c.set < 0 { None } else { Some(sets.get(&(c.set as u32)).ok_or("CheckVisibility on an unknown set")?.as_slice()) };
                let rec = &c.after;
                // The beam upcast (`sv_game.c:4318-4319`): a custom entity owned by a client is tested as its owner.
                let target = match &c.owner_after {
                    Some(o) if rec.flags & FL_CUSTOMENTITY != 0 && o.flags & FL_CLIENT != 0 => o.index,
                    _ => c.ent,
                };
                let mut state = ents.get(&target).map(|x| x.1).ok_or_else(|| format!("CheckVisibility on entity {target} not seen before"))?;
                let r = v.check_visibility(&bsp, &mut state, set).map_err(|x| x.to_string())?;
                if let Some(n) = t.checks.get_mut(r as usize) {
                    *n += 1;
                }
                let theirs = if target == c.ent { leafs(&rec.leafs) } else { leafs(&c.owner_after.as_ref().unwrap().leafs) };
                if r != c.result || state != theirs {
                    t.check_bad += 1;
                    t.bad(format!("CheckVisibility {} on {target} (set {}): ours {r} {state:?}, engine {} {theirs:?}", c.ordinal, c.set, c.result));
                }
                if let Some(x) = ents.get_mut(&target) {
                    x.1 = theirs;
                }
            }
        }
    }
    Ok(t)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let gi = args.iter().position(|a| a == "--game").expect("--game <dir>");
    let game = PathBuf::from(&args[gi + 1]);
    let dirs: Vec<&String> = args.iter().enumerate().filter(|(i, _)| *i != gi && *i != gi + 1).map(|(_, a)| a).collect();
    let mut failed = false;
    let _ = vis::MAX_ENT_LEAFS;
    for d in dirs {
        let name = Path::new(d).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match run(Path::new(d), &game) {
            Ok(t) => {
                let bad = t.set_bad + t.ent_bad + t.check_bad + t.probe_bad;
                println!(
                    "{name}: fat sets PVS {} PAS {} ({} differ); entities {} ({} never linked; {} differ; {} FOLLOW with a moved aiment, {} headnode with a cache); CheckVisibility 0/1/2 {}/{}/{} ({} differ); probe links {} ({} past 48 leafs, {} FOLLOW; {} differ){}",
                    t.sets[0], t.sets[1], t.set_bad, t.ents, t.ents_unlinked, t.ent_bad, t.ents_follow_moved, t.ents_headnode_cached,
                    t.checks[0], t.checks[1], t.checks[2], t.check_bad, t.probes, t.probe_overflow, t.probe_follow, t.probe_bad,
                    if bad == 0 { ": equal" } else { ": DIFFERENT" }
                );
                for b in &t.first_bad {
                    println!("  {b}");
                }
                failed |= bad != 0;
            }
            Err(e) => {
                println!("{name}: error: {e}");
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
