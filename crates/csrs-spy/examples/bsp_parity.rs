// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 3d: `csrs-bsp` against the engine. Loads a map with `csrs-bsp` and compares every value with the
//! brush models the SSE2 engine held after loading it (`models.bin`, format `CSRSMD01`, from `BSPDUMP=1`).
//! Floats are compared by their bits.
//!
//!   bsp_parity <models.bin> --bsp <map.bsp> [--out <report.md>]
//!
//! Exit 1 on any difference. The report holds counts and field names only (no map content).
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use csrs_bsp::{Bsp, Child, ClipSource, LoadOptions, PlayerHulls};
use csrs_spy::mdump::{self, clip, Dump};

/// The player hulls after ReGameDLL's `GetHullBounds` (`dlls/client.cpp:5375-5402`, `dlls/util.h`): hulls
/// 0-2 from the game (the ducked hull reaches z = 32), hull 3 the engine's default (`pm_trace.c:29-45`).
const CS_HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
};

#[derive(Default)]
struct Cmp {
    /// per category: (values compared, differences)
    counts: BTreeMap<&'static str, (u64, u64)>,
    examples: Vec<String>,
}

impl Cmp {
    fn eq<T: PartialEq + std::fmt::Debug>(&mut self, cat: &'static str, what: impl FnOnce() -> String, dump: T, ours: T) {
        let e = self.counts.entry(cat).or_default();
        e.0 += 1;
        if dump != ours {
            e.1 += 1;
            if self.examples.len() < 40 {
                self.examples.push(format!("{cat}: {}: engine {dump:?}, csrs-bsp {ours:?}", what()));
            }
        }
    }
    fn f(&mut self, cat: &'static str, what: impl FnOnce() -> String, dump: &[f32], ours: &[f32]) {
        let b = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        self.eq(cat, what, b(dump), b(ours));
    }
    fn bad(&self) -> u64 {
        self.counts.values().map(|c| c.1).sum()
    }
}

fn opt_i(o: Option<u32>) -> i32 {
    o.map_or(-1, |v| v as i32)
}

fn child(c: Child) -> i32 {
    match c {
        Child::Node(n) => n.0 as i32,
        Child::Leaf(l) => -1 - l.0 as i32,
    }
}

fn compare(d: &Dump, b: &Bsp, map: &str, c: &mut Cmp) {
    let x = &d.world;
    // Models.
    c.eq("model count", String::new, d.models.len(), b.models.len());
    for (k, (dm, m)) in d.models.iter().zip(&b.models).enumerate() {
        let name = if k == 0 { format!("maps/{map}.bsp") } else { format!("*{k}") };
        let w = || format!("model {}", k + 1);
        c.eq("model index and name", w, (dm.index, dm.name.clone()), (k as i32 + 1, name.into_bytes()));
        c.eq("model type", w, dm.kind, 0);
        c.eq("model flags", w, dm.flags as u32, m.flags);
        c.f("model bounds and radius", w, &[dm.mins, dm.maxs, [dm.radius; 3]].concat(), &[m.mins, m.maxs, [m.radius; 3]].concat());
        c.eq("model surfaces", w, (dm.firstmodelsurface, dm.nummodelsurfaces), (m.firstmodelsurface, m.nummodelsurfaces));
        let counts = [
            b.submodels.len() as i32,
            b.planes.len() as i32,
            m.numleafs,
            b.vertexes.len() as i32,
            b.edges.len() as i32,
            b.nodes.len() as i32,
            b.texinfo.len() as i32,
            b.surfaces.len() as i32,
            b.surfedges.len() as i32,
            b.clipnodes.len() as i32,
            b.marksurfaces.len() as i32,
            b.textures.len() as i32,
        ];
        c.eq("model array counts", w, dm.counts, counts);
        if k > 0 {
            c.eq("inline models share the world's arrays", w, dm.shared, mdump::shared::ALL);
        }
        // Non-null arrays: everything this map has, except the model's own clip-node pointer, which the
        // engine never fills ("FIXME: fill mod->clipnodes?", `mod_bmodel.c:3825`).
        let lens = [
            b.submodels.len(),
            b.planes.len(),
            b.leafs.len(),
            b.vertexes.len(),
            b.edges.len(),
            b.nodes.len(),
            b.texinfo.len(),
            b.surfaces.len(),
            b.surfedges.len(),
            0,
            b.marksurfaces.len(),
            b.textures.len(),
            b.visdata.len(),
            usize::from(b.surfaces.iter().any(|s| s.light_offset.is_some())),
            1,
        ];
        let present = lens.iter().enumerate().filter(|(_, &n)| n > 0).fold(0u32, |a, (i, _)| a | 1 << i);
        c.eq("model arrays present", w, dm.present, present);
        for (j, (dh, h)) in dm.hulls.iter().zip(&m.hulls).enumerate() {
            let wh = || format!("model {} hull {j}", k + 1);
            let src = match h.clipnodes {
                ClipSource::None => clip::NULL,
                ClipSource::Hull0 => clip::WORLD_HULL0,
                ClipSource::ClipNodes => clip::WORLD_HULL1,
            };
            c.eq("hull arrays", wh, (dh.clipnodes, dh.planes), (src, i32::from(h.planes)));
            c.eq("hull clip node range", wh, (dh.firstclipnode, dh.lastclipnode), (h.firstclipnode, h.lastclipnode));
            c.f("hull sizes", wh, &[dh.clip_mins, dh.clip_maxs].concat(), &[h.clip_mins, h.clip_maxs].concat());
        }
    }
    // Submodels, with the origins found in the entities.
    c.eq("submodel count", String::new, x.submodels.len(), b.submodels.len());
    for (i, (ds, s)) in x.submodels.iter().zip(&b.submodels).enumerate() {
        let w = || format!("submodel {i}");
        c.f("submodel bounds and origin", w, &[ds.mins, ds.maxs, ds.origin].concat(), &[s.mins, s.maxs, s.origin].concat());
        c.eq("submodel fields", w, (ds.headnode, ds.visleafs, ds.firstface, ds.numfaces), (s.headnode, s.visleafs, s.firstface, s.numfaces));
    }
    c.eq("plane count", String::new, x.planes.len(), b.planes.len());
    for (i, (dp, p)) in x.planes.iter().zip(&b.planes).enumerate() {
        let w = || format!("plane {i}");
        c.f("plane normal and distance", w, &[&dp.normal[..], &[dp.dist]].concat(), &[&p.normal[..], &[p.dist]].concat());
        c.eq("plane type and sign bits", w, (dp.kind, dp.signbits), (p.kind, p.signbits));
    }
    c.eq("node count", String::new, x.nodes.len(), b.nodes.len());
    for (i, (dn, n)) in x.nodes.iter().zip(&b.nodes).enumerate() {
        let w = || format!("node {i}");
        c.eq("node contents", w, dn.contents, 0);
        c.f("node bounds", w, &dn.minmaxs, &[n.mins, n.maxs].concat());
        c.eq("node links", w, (dn.parent, dn.plane, dn.children), (opt_i(n.parent.map(|p| p.0)), n.plane.0 as i32, n.children.map(child)));
        c.eq("node faces", w, (dn.firstsurface, dn.numsurfaces), (n.firstsurface, n.numsurfaces));
    }
    // The dump holds the leafs any node reaches; the file can have more.
    c.eq("leafs in the dump within the file's", String::new, true, x.leafs.len() <= b.leafs.len());
    for (i, (dl, l)) in x.leafs.iter().zip(&b.leafs).enumerate() {
        let w = || format!("leaf {i}");
        c.eq("leaf contents and cluster", w, (dl.contents, dl.cluster), (l.contents, l.cluster));
        c.f("leaf bounds", w, &dl.minmaxs, &[l.mins, l.maxs].concat());
        c.eq("leaf parent", w, dl.parent, opt_i(l.parent.map(|p| p.0)));
        c.eq("leaf visibility offset", w, dl.vis, l.vis.unwrap_or(-1));
        c.eq("leaf mark surfaces", w, (dl.firstmarksurface, dl.nummarksurfaces), (l.firstmarksurface as i32, l.nummarksurfaces as i32));
        c.eq("leaf ambient", w, dl.ambient, l.ambient);
    }
    let cn = |v: &[mdump::ClipNode]| v.iter().map(|c| (c.planenum, c.children)).collect::<Vec<_>>();
    let cb = |v: &[csrs_bsp::ClipNode]| v.iter().map(|c| (c.planenum, c.children)).collect::<Vec<_>>();
    c.eq("hull 1-3 clip nodes", String::new, cn(&x.clipnodes1), cb(&b.clipnodes));
    c.eq("hull 0 clip nodes", String::new, cn(&x.clipnodes0), cb(&b.hull0));
    c.eq("surface count", String::new, x.surfaces.len(), b.surfaces.len());
    for (i, (ds, s)) in x.surfaces.iter().zip(&b.surfaces).enumerate() {
        let w = || format!("surface {i}");
        c.eq("surface links", w, (ds.plane, ds.texinfo), (opt_i(s.plane.map(|p| p.0)), opt_i(s.texinfo.map(|t| t.0))));
        c.eq("surface flags", w, ds.flags as u32, s.flags);
        c.eq("surface edges and styles", w, (ds.firstedge, ds.numedges, ds.styles), (s.firstedge, s.numedges, s.styles));
        c.eq("surface texture extents", w, (ds.texturemins, ds.extents), (s.texturemins, s.extents));
        c.eq("surface light offset", w, ds.samples, s.light_offset.unwrap_or(-1));
        c.f("surface bounds and centre", w, &[ds.mins, ds.maxs, ds.origin].concat(), &[s.mins, s.maxs, s.origin].concat());
        c.eq("surface bevel present", w, ds.bevel.is_some(), s.bevel.is_some());
        if let (Some(db), Some(bb)) = (&ds.bevel, &s.bevel) {
            c.eq("bevel contents and edge count", w, (db.contents, db.edges.len()), (bb.contents, bb.edges.len()));
            c.f("bevel centre and radius", w, &[&db.origin[..], &[db.radius]].concat(), &[&bb.origin[..], &[bb.radius]].concat());
            for (k, (de, e)) in db.edges.iter().zip(&bb.edges).enumerate() {
                let we = || format!("surface {i} bevel edge {k}");
                c.f("bevel planes", we, &[&de.normal[..], &[de.dist]].concat(), &[&e.normal[..], &[e.dist]].concat());
                c.eq("bevel plane type", we, (de.kind, de.signbits), (e.kind, 0));
            }
        }
    }
    c.eq("texinfo count", String::new, x.texinfo.len(), b.texinfo.len());
    for (i, (dt, t)) in x.texinfo.iter().zip(&b.texinfo).enumerate() {
        let w = || format!("texinfo {i}");
        c.f("texinfo vectors", w, &dt.vecs, &t.vecs.concat());
        c.eq("texinfo texture, flags, face info", w, (dt.texture, dt.flags, dt.has_faceinfo), (t.texture.0 as i32, t.flags, false));
    }
    c.eq("texture count", String::new, x.textures.len(), b.textures.len());
    for (i, (dt, t)) in x.textures.iter().zip(&b.textures).enumerate() {
        let w = || format!("texture {i}");
        let Some(dt) = dt else {
            c.eq("texture present", w, false, true);
            continue;
        };
        c.eq("texture name and size", w, (dt.name, dt.width, dt.height), (t.name, t.width, t.height));
        c.eq(
            "texture animation",
            w,
            (dt.anim_total, dt.anim_min, dt.anim_max, dt.anim_next, dt.alternate_anims),
            (t.anim_total, t.anim_min, t.anim_max, opt_i(t.anim_next.map(|a| a.0)), opt_i(t.alternate_anims.map(|a| a.0))),
        );
    }
    let bits = |v: &[[f32; 3]]| v.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
    c.eq("vertexes", String::new, bits(&x.vertexes), bits(&b.vertexes));
    c.eq("edges", String::new, &x.edges, &b.edges);
    c.eq("surfedges", String::new, &x.surfedges, &b.surfedges);
    c.eq("mark surfaces", String::new, x.marksurfaces.clone(), b.marksurfaces.iter().map(|s| s.0 as i32).collect::<Vec<_>>());
    c.eq("visibility (rows the leafs use)", String::new, x.visdata.as_slice(), b.visdata.get(..x.visdata.len()).unwrap_or(&[]));
    c.eq("entity text", String::new, x.entities.as_slice(), b.entity_text());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (Some(dump_path), Some(bsp_path)) = (args.first().cloned(), opt("--bsp")) else {
        eprintln!("usage: bsp_parity <models.bin> --bsp <map.bsp> [--out <report.md>]");
        std::process::exit(2);
    };
    let dump = Dump::read(&std::fs::read(&dump_path).expect("read dump")).expect("parse dump");
    let file = std::fs::read(&bsp_path).expect("read bsp");
    let map = PathBuf::from(&bsp_path).file_stem().unwrap().to_string_lossy().into_owned();
    let mut r = String::new();
    let _ = writeln!(r, "# bsp_parity: `csrs-bsp` against the engine's model dump\n");
    for k in ["map", "reference", "engine_sha256", "gamelib_sha256", "leafs_dumped", "anomalies"] {
        let _ = writeln!(r, "- {k}: `{}`", dump.info(k).unwrap_or("?"));
    }
    let bsp = match csrs_bsp::load(&file, &LoadOptions { world: true, hulls: CS_HULLS, entities: None }) {
        Ok(b) => b,
        Err(e) => {
            println!("{r}\ncsrs-bsp refused the map: {e}");
            std::process::exit(1);
        }
    };
    let _ = writeln!(r, "- map file leafs: {}, csrs-bsp warnings: {}\n", bsp.leafs.len(), bsp.warnings.len());
    let mut c = Cmp::default();
    if dump.info("map") != Some(&format!("maps/{map}.bsp")) {
        c.eq("dump is of this map", String::new, dump.info("map").unwrap_or("?").to_string(), format!("maps/{map}.bsp"));
    }
    compare(&dump, &bsp, &map, &mut c);
    let _ = writeln!(r, "| what | comparisons | differences |\n|---|---:|---:|");
    for (k, (n, bad)) in &c.counts {
        let _ = writeln!(r, "| {k} | {n} | {bad} |");
    }
    let total: u64 = c.counts.values().map(|v| v.0).sum();
    let _ = writeln!(r, "\n**{total} comparisons (an array compared whole counts once), {} differences.**", c.bad());
    for e in &c.examples {
        let _ = writeln!(r, "- {e}");
    }
    print!("{r}");
    if let Some(out) = opt("--out") {
        std::fs::write(out, &r).expect("write report");
    }
    if c.bad() > 0 {
        std::process::exit(1);
    }
}
