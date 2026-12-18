// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 3d: csrs-bsp against goldsrc-rs 2.0.0 (MIT), an independent reader of the same files. For every
//! field csrs-bsp copies from a lump without deriving it, the two must agree; for the fields csrs-bsp derives
//! (submodel bounds, light offsets, texture names), the file's value is put through the documented rule first.
//! Prints one line per map with counts only (no map content).
use csrs_bsp::{Child, LoadOptions, PlayerHulls};

const HULLS: PlayerHulls = PlayerHulls { mins: [[0.0; 3]; 4], maxs: [[0.0; 3]; 4] };

#[derive(Default)]
struct Cmp {
    n: u64,
    bad: Vec<String>,
}

impl Cmp {
    fn eq<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, a: T, b: T) {
        self.n += 1;
        if a != b && self.bad.len() < 5 {
            self.bad.push(format!("{what}: goldsrc-rs {a:?}, csrs-bsp {b:?}"));
        }
    }
}

fn bits3(v: &[goldsrc_rs::common::Vec3f]) -> Vec<[u32; 3]> {
    v.iter().map(|p| p.map(|x| x.get().to_bits())).collect()
}

fn check(file: &[u8]) -> Result<Cmp, String> {
    let g = goldsrc_rs::bsp::level(file).map_err(|e| format!("goldsrc-rs: {e}"))?;
    let b = csrs_bsp::load(file, &LoadOptions { world: true, hulls: HULLS, entities: None }).map_err(|e| format!("csrs-bsp: {e}"))?;
    let mut c = Cmp::default();
    c.eq("entities", g.entities, b.entities.as_slice());
    c.eq("visdata", g.visdata, b.visdata.as_slice());
    c.eq("plane count", g.planes.len(), b.planes.len());
    for (x, y) in g.planes.iter().zip(&b.planes) {
        c.eq("plane", (x.normal.map(|v| v.get().to_bits()), x.distance.get().to_bits(), x.ty.get() as u8), (y.normal.map(f32::to_bits), y.dist.to_bits(), y.kind));
    }
    c.eq("vertexes", bits3(g.vertices), b.vertexes.iter().map(|p| p.map(f32::to_bits)).collect());
    c.eq("edges", g.edges.iter().map(|e| [e[0].get(), e[1].get()]).collect::<Vec<_>>(), b.edges.clone());
    c.eq("surfedges", g.surfedges.iter().map(|e| e.get()).collect::<Vec<_>>(), b.surfedges.clone());
    c.eq("node count", g.nodes.len(), b.nodes.len());
    for (x, y) in g.nodes.iter().zip(&b.nodes) {
        let ch = y.children.map(|k| match k {
            Child::Node(n) => n.0 as i16,
            Child::Leaf(l) => -1 - l.0 as i16,
        });
        let mm = |v: &goldsrc_rs::common::Vec3s| v.map(|s| f32::from(s.get()));
        c.eq("node", (x.plane_id.get(), x.children.map(|v| v.get()), mm(&x.bounds.min), mm(&x.bounds.max), x.first_face_id.get(), x.faces_num.get()), (y.plane.0, ch, y.mins, y.maxs, y.firstsurface, y.numsurfaces));
    }
    c.eq("texinfo count", g.texture_infos.len(), b.texinfo.len());
    for (x, y) in g.texture_infos.iter().zip(&b.texinfo) {
        let v = |a: &goldsrc_rs::common::Vec3f, s: f32| [a[0].get(), a[1].get(), a[2].get(), s].map(f32::to_bits);
        let id = x.texture_id.get();
        // csrs-bsp clamps a texture out of range to 0; flags are the low 16 bits, signed.
        let want = if (id as usize) < b.textures.len() { id } else { 0 };
        c.eq("texinfo", (v(&x.s, x.s_shift.get()), v(&x.t, x.t_shift.get()), want, x.flags.get() as u16 as i16 as i32), (y.vecs[0].map(f32::to_bits), y.vecs[1].map(f32::to_bits), y.texture.0, y.flags));
    }
    c.eq("face count", g.faces.len(), b.surfaces.len());
    for (x, y) in g.faces.iter().zip(&b.surfaces) {
        let Some(p) = y.plane else { continue };
        let lo = x.lightmap_offset.get() as i32;
        let light = (lo != -1 && !g.lighting.is_empty()).then(|| (lo / b.lightmap_samples as i32).wrapping_mul(3));
        c.eq(
            "face",
            (u32::from(x.plane_id.get()), x.plane_side.get() != 0, x.first_surfedge_id.get() as i32, i32::from(x.surfedges_num.get() as i16), u32::from(x.texture_info_id.get()), x.lighting_styles, light),
            (p.0, y.flags & csrs_bsp::surf::PLANEBACK != 0, y.firstedge, y.numedges, y.texinfo.map_or(u32::MAX, |t| t.0), y.styles, y.light_offset),
        );
    }
    c.eq("clipnodes", g.clip_nodes.iter().map(|n| (n.plane_id.get() as i32, n.children.map(|v| v.get()))).collect::<Vec<_>>(), b.clipnodes.iter().map(|n| (n.planenum, n.children)).collect());
    c.eq("leaf count", g.leaves.len(), b.leafs.len());
    for (x, y) in g.leaves.iter().zip(&b.leafs) {
        let mm = |v: &goldsrc_rs::common::Vec3s| v.map(|s| f32::from(s.get()));
        let vo = x.vis_offset.get();
        let vis = if vo == -1 || (g.visdata.is_empty() && vo == 0) { None } else { Some(vo) };
        c.eq(
            "leaf",
            (x.contents.get(), vis, mm(&x.bounds.min), mm(&x.bounds.max), u32::from(x.first_mark_surface_id.get()), u32::from(x.mark_surfaces_num.get()), x.ambient_levels),
            (y.contents, y.vis, y.mins, y.maxs, y.firstmarksurface, y.nummarksurfaces, y.ambient),
        );
    }
    c.eq("mark surfaces", g.mark_surfaces.iter().map(|m| u32::from(m.get())).collect::<Vec<_>>(), b.marksurfaces.iter().map(|m| m.0).collect());
    c.eq("model count", g.models.len(), b.submodels.len());
    for (x, y) in g.models.iter().zip(&b.submodels) {
        let widen = |v: f32, empty: f32, d: f32| if v == empty { d } else { v + d };
        let lo = x.bounds.min.map(|v| widen(v.get(), 999_999.0, -1.0).to_bits());
        let hi = x.bounds.max.map(|v| widen(v.get(), -999_999.0, 1.0).to_bits());
        let file_origin = x.origin.map(|v| v.get());
        // The origin is the file's unless it is zero, then the entity's (csrs-bsp's `find_model_origin`).
        let origin_same = file_origin == [0.0; 3] || file_origin == y.origin;
        c.eq(
            "model",
            (lo, hi, origin_same, x.nodes.map(|v| v.get()), x.vis_leafs.get(), x.first_face_id.get() as i32, x.faces_num.get() as i32),
            (y.mins.map(f32::to_bits), y.maxs.map(f32::to_bits), true, y.headnode, y.visleafs, y.firstface, y.numfaces),
        );
    }
    c.eq("texture count", g.textures.len(), b.textures.len());
    for (x, y) in g.textures.iter().zip(&b.textures) {
        let mut name = x.header.name;
        let end = name.iter().position(|&ch| ch == 0).unwrap_or(16).min(15);
        name[end..].fill(0);
        name.make_ascii_lowercase();
        c.eq("texture", (name, x.header.width.get(), x.header.height.get()), (y.name, y.width, y.height));
    }
    Ok(c)
}

fn main() {
    let (mut same, mut differ, mut failed, mut total) = (0, 0, 0, 0u64);
    for path in std::env::args().skip(1) {
        let file = std::fs::read(&path).expect("read map");
        match check(&file) {
            Ok(c) if c.bad.is_empty() => {
                same += 1;
                total += c.n;
                println!("{path}\tSAME\t{}", c.n);
            }
            Ok(c) => {
                differ += 1;
                println!("{path}\tDIFFERENT\t{}\t{}", c.n, c.bad.join(" | "));
            }
            Err(e) => {
                failed += 1;
                println!("{path}\tFAILED\t{e}");
            }
        }
    }
    eprintln!("same {same}, different {differ}, failed {failed}; {total} comparisons on the maps that agree");
    if differ + failed > 0 {
        std::process::exit(1);
    }
}
