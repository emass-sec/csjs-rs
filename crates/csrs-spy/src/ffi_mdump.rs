// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: the **brush-model dump** (`CSRS_SPY_BSPDUMP=1`), the oracle for `csrs-bsp` (S4 task 3a).
//!
//! The engine looks up `Server_GetPhysicsInterface` in the game library (`SV_InitPhysicsAPI`,
//! `sv_phys.c:2101-2128`). The spy exports it: when the real game library has it too, the call is forwarded;
//! otherwise the spy returns 0, which leaves the engine exactly as a missing export does (the physics
//! functions cleared, `Host_ValidateEngineFeatures(mask, 0)`), apart from one console warning
//! (`sv_game.c:5303-5306`). The original ReGameDLL has no such export (its dynamic symbol table, read with
//! `nm -D`). Either way the spy keeps the engine's API pointer, whose `pfnGetModel` returns the engine's own
//! `model_t` for a model index (`SV_ModelHandle`, `server.h:492-497`) and whose `pfnGetHeadnode` returns the
//! area tree (`SV_GetHeadNode`, `sv_phys.c:1852-1855`).
//!
//! At the first `StartFrame`, with the map loaded and its entities spawned, the spy walks every brush model
//! and writes `models.bin` (format `CSRSMD01`, `mdump.rs`) to `$CSRS_SPY_OUT`. Offsets come from
//! `experiments/model-layout/layout.txt`, measured from the engine's headers with the build's own flags.
//! Nothing here writes to the engine's memory, and the reads stay inside the arrays the engine itself uses.

use core::ffi::{c_int, c_void};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::ffi::{real, server_print};
use crate::mdump::{self, clip, AreaNode, Bevel, ClipNode, Dump, Hull, Leaf, Model, Node, Plane, SubModel, Surface, TexInfo, Texture};

static API: AtomicUsize = AtomicUsize::new(0);
static DONE: AtomicBool = AtomicBool::new(false);

/// Sizes and offsets on the i686 build, from `experiments/model-layout/layout.txt`.
mod lay {
    pub const API_GET_MODEL: usize = 12;
    pub const API_GET_HEADNODE: usize = 16;
    pub const MOD_BRUSH: i32 = 0;
    pub const MAX_MODELS: i32 = 4096;
    pub const AREA_NODES: usize = 32;

    pub const MODEL_TYPE: usize = 68;
    pub const MODEL_FLAGS: usize = 80;
    pub const MODEL_MINS: usize = 84;
    pub const MODEL_MAXS: usize = 96;
    pub const MODEL_RADIUS: usize = 108;
    pub const MODEL_FIRSTMODELSURFACE: usize = 112;
    pub const MODEL_NUMMODELSURFACES: usize = 116;
    pub const MODEL_HULLS: usize = 208;
    /// (count, pointer) offsets in [`crate::mdump::Model::counts`] order, then the arrays without a count.
    pub const MODEL_ARRAYS: [(usize, usize); 12] =
        [(120, 124), (128, 132), (136, 140), (144, 148), (152, 156), (160, 164), (168, 172), (176, 180), (184, 188), (192, 196), (200, 204), (368, 372)];
    pub const MODEL_VISDATA: usize = 376;
    pub const MODEL_LIGHTDATA: usize = 380;
    pub const MODEL_ENTITIES: usize = 384;

    pub const HULL: usize = 40;
    pub const PLANE: usize = 20;
    pub const DMODEL: usize = 64;
    pub const NODE: usize = 52;
    pub const LEAF: usize = 60;
    pub const CLIPNODE: usize = 8;
    pub const SURFACE: usize = 92;
    pub const TEXINFO: usize = 44;
    pub const VERTEX: usize = 12;
    pub const EDGE: usize = 8;
    pub const AREANODE: usize = 40;
    pub const EXTRA_BEVEL: usize = 104;
}

#[no_mangle]
pub unsafe extern "C" fn Server_GetPhysicsInterface(version: c_int, api: *const c_void, table: *mut c_void) -> c_int {
    API.store(api as usize, Ordering::Relaxed);
    let f = real(c"Server_GetPhysicsInterface");
    if f.is_null() {
        return 0;
    }
    let f: unsafe extern "C" fn(c_int, *const c_void, *mut c_void) -> c_int = core::mem::transmute(f);
    f(version, api, table)
}

/// The engine's area tree (`SV_GetHeadNode` through the physics API), or 0 before the engine offered the API.
pub unsafe fn headnode() -> usize {
    let api = API.load(Ordering::Relaxed);
    if api == 0 {
        return 0;
    }
    let get_headnode: unsafe extern "C" fn() -> usize = core::mem::transmute(rd::<usize>(api + lay::API_GET_HEADNODE));
    get_headnode()
}

/// Called at every `StartFrame`; dumps once, at the first frame after a map load, if `CSRS_SPY_BSPDUMP=1`.
pub unsafe fn start_frame() {
    if DONE.load(Ordering::Relaxed) || std::env::var("CSRS_SPY_BSPDUMP").as_deref() != Ok("1") {
        return;
    }
    DONE.store(true, Ordering::Relaxed);
    let api = API.load(Ordering::Relaxed);
    if api == 0 {
        server_print("model dump: the engine never asked for Server_GetPhysicsInterface");
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var("CSRS_SPY_OUT").unwrap_or_else(|_| "/out".into()));
    match dump(api) {
        Ok(d) => {
            let bytes = d.to_bytes();
            let path = dir.join(mdump::FILE);
            match std::fs::write(&path, &bytes) {
                Ok(()) => server_print(&format!("model dump: {} brush models, {} bytes, {}", d.models.len(), bytes.len(), mdump::FILE)),
                Err(e) => server_print(&format!("model dump: {}: {e}", path.display())),
            }
        }
        Err(e) => server_print(&format!("model dump failed: {e}")),
    }
}

unsafe fn rd<T: Copy>(addr: usize) -> T {
    (addr as *const T).read_unaligned()
}

unsafe fn v3(addr: usize) -> [f32; 3] {
    [rd(addr), rd(addr + 4), rd(addr + 8)]
}

/// An array of the world model: base address, element size, element count.
#[derive(Clone, Copy)]
struct Arr {
    base: usize,
    size: usize,
    count: usize,
}

impl Arr {
    fn at(&self, i: usize) -> usize {
        self.base + i * self.size
    }
    /// The index of an element pointer, -1 for null, `None` for anything else.
    fn index(&self, p: usize) -> Option<i32> {
        if p == 0 {
            return Some(-1);
        }
        let off = p.checked_sub(self.base)?;
        (off % self.size == 0 && off / self.size < self.count).then_some((off / self.size) as i32)
    }
}

/// Anything that does not fit the expected layout is noted, never a panic (a panic here would abort the engine).
#[derive(Default)]
struct Ctx {
    anomalies: Vec<String>,
    total: usize,
}

impl Ctx {
    fn note(&mut self, what: String) {
        self.total += 1;
        if self.anomalies.len() < 64 {
            self.anomalies.push(what);
        }
    }
    fn index(&mut self, what: &str, arr: &Arr, p: usize) -> i32 {
        arr.index(p).unwrap_or_else(|| {
            self.note(format!("{what}: pointer outside its array"));
            i32::MIN
        })
    }
}

unsafe fn plane(a: usize) -> Plane {
    let [kind, signbits]: [u8; 2] = rd(a + 16);
    Plane { normal: v3(a), dist: rd(a + 12), kind, signbits }
}

unsafe fn model_header(index: i32, m: usize, world: usize) -> Model {
    let name: [u8; 64] = rd(m);
    let len = name.iter().position(|&b| b == 0).unwrap_or(64);
    let mut out = Model {
        index,
        name: name[..len].to_vec(),
        kind: rd(m + lay::MODEL_TYPE),
        flags: rd(m + lay::MODEL_FLAGS),
        mins: v3(m + lay::MODEL_MINS),
        maxs: v3(m + lay::MODEL_MAXS),
        radius: rd(m + lay::MODEL_RADIUS),
        firstmodelsurface: rd(m + lay::MODEL_FIRSTMODELSURFACE),
        nummodelsurfaces: rd(m + lay::MODEL_NUMMODELSURFACES),
        ..Model::default()
    };
    let mut ptrs: Vec<usize> = lay::MODEL_ARRAYS.iter().map(|&(_, p)| p).collect();
    ptrs.extend([lay::MODEL_VISDATA, lay::MODEL_LIGHTDATA, lay::MODEL_ENTITIES]);
    // Bit order of `mdump::shared`: submodels, planes, leafs, vertexes, edges, nodes, texinfo, surfaces,
    // surfedges, clipnodes, marksurfaces, textures, visdata, lightdata, entities.
    for (bit, &off) in ptrs.iter().enumerate() {
        let p: usize = rd(m + off);
        if p != 0 {
            out.present |= 1 << bit;
        }
        if p == rd::<usize>(world + off) {
            out.shared |= 1 << bit;
        }
    }
    for (k, &(c, _)) in lay::MODEL_ARRAYS.iter().enumerate() {
        out.counts[k] = rd(m + c);
    }
    let w_planes: usize = rd(world + 132);
    let w_hull0: usize = rd(world + lay::MODEL_HULLS);
    let w_hull1: usize = rd(world + lay::MODEL_HULLS + lay::HULL);
    for (j, h) in out.hulls.iter_mut().enumerate() {
        let a = m + lay::MODEL_HULLS + j * lay::HULL;
        let (cn, pl): (usize, usize) = (rd(a), rd(a + 4));
        *h = Hull {
            clipnodes: match cn {
                0 => clip::NULL,
                _ if cn == w_hull0 => clip::WORLD_HULL0,
                _ if cn == w_hull1 => clip::WORLD_HULL1,
                _ => clip::OTHER,
            },
            planes: match pl {
                0 => 0,
                _ if pl == w_planes => 1,
                _ => 2,
            },
            firstclipnode: rd(a + 8),
            lastclipnode: rd(a + 12),
            clip_mins: v3(a + 16),
            clip_maxs: v3(a + 28),
        };
    }
    out
}

unsafe fn dump(api: usize) -> Result<Dump, String> {
    let get_model: unsafe extern "C" fn(c_int) -> usize = core::mem::transmute(rd::<usize>(api + lay::API_GET_MODEL));
    let get_headnode: unsafe extern "C" fn() -> usize = core::mem::transmute(rd::<usize>(api + lay::API_GET_HEADNODE));
    let world = get_model(1);
    if world == 0 || rd::<i32>(world + lay::MODEL_TYPE) != lay::MOD_BRUSH {
        return Err("model 1 is not a brush model".into());
    }
    let mut d = Dump::default();
    let mut cx = Ctx::default();
    for index in 1..lay::MAX_MODELS {
        let m = get_model(index);
        if m != 0 && rd::<i32>(m + lay::MODEL_TYPE) == lay::MOD_BRUSH {
            d.models.push(model_header(index, m, world));
        }
    }
    let w = &d.models[0];
    let count = |k: usize| w.counts[k].max(0) as usize;
    let arr = |k: usize, size: usize| Arr { base: rd(world + lay::MODEL_ARRAYS[k].1), size, count: count(k) };
    let submodels = arr(0, lay::DMODEL);
    let planes = arr(1, lay::PLANE);
    let vertexes = arr(3, lay::VERTEX);
    let edges = arr(4, lay::EDGE);
    let nodes = arr(5, lay::NODE);
    let texinfo = arr(6, lay::TEXINFO);
    let surfaces = arr(7, lay::SURFACE);
    let surfedges = arr(8, 4);
    let marks = arr(10, 4);
    let textures = arr(11, 4);
    let hull0 = Arr { base: rd(world + lay::MODEL_HULLS), size: lay::CLIPNODE, count: count(5) };
    let hull1 = Arr { base: rd(world + lay::MODEL_HULLS + lay::HULL), size: lay::CLIPNODE, count: count(9) };
    let visdata: usize = rd(world + lay::MODEL_VISDATA);
    let lightdata: usize = rd(world + lay::MODEL_LIGHTDATA);
    let x = &mut d.world;

    for i in 0..submodels.count {
        let a = submodels.at(i);
        x.submodels.push(SubModel {
            mins: v3(a),
            maxs: v3(a + 12),
            origin: v3(a + 24),
            headnode: [rd(a + 36), rd(a + 40), rd(a + 44), rd(a + 48)],
            visleafs: rd(a + 52),
            firstface: rd(a + 56),
            numfaces: rd(a + 60),
        });
    }
    x.planes = (0..planes.count).map(|i| plane(planes.at(i))).collect();

    // Leafs: the engine keeps no count for the array (`numleafs` becomes `visleafs`, `Mod_SetupSubmodels`),
    // so it is taken from the nodes: up to the highest leaf any node points to, and at least `visleafs + 1`.
    let leaf_base: usize = rd(world + lay::MODEL_ARRAYS[2].1);
    let mut nleafs = (x.submodels.first().map_or(0, |s| s.visleafs).max(0) + 1) as usize;
    let mut children = Vec::with_capacity(nodes.count);
    for i in 0..nodes.count {
        let a = nodes.at(i);
        let mut c = [0i32; 2];
        for (j, slot) in c.iter_mut().enumerate() {
            let p: usize = rd(a + 40 + 4 * j);
            *slot = if let Some(n) = nodes.index(p).filter(|&n| n >= 0) {
                n
            } else {
                match p.checked_sub(leaf_base).filter(|off| off % lay::LEAF == 0 && off / lay::LEAF < 1 << 20) {
                    Some(off) => {
                        nleafs = nleafs.max(off / lay::LEAF + 1);
                        -1 - (off / lay::LEAF) as i32
                    }
                    None => {
                        cx.note(format!("node {i}: child {j} is neither a node nor a leaf"));
                        i32::MIN
                    }
                }
            };
        }
        children.push(c);
    }
    for (i, c) in children.into_iter().enumerate() {
        let a = nodes.at(i);
        let parent = cx.index("node parent", &nodes, rd(a + 32));
        let plane = cx.index("node plane", &planes, rd(a + 36));
        x.nodes.push(Node {
            contents: rd(a),
            minmaxs: [rd(a + 8), rd(a + 12), rd(a + 16), rd(a + 20), rd(a + 24), rd(a + 28)],
            parent,
            plane,
            children: c,
            firstsurface: rd(a + 48),
            numsurfaces: rd(a + 50),
        });
    }
    let leafs = Arr { base: leaf_base, size: lay::LEAF, count: nleafs };
    let visbytes = ((x.submodels.first().map_or(0, |s| s.visleafs) + 7) >> 3).max(0) as usize;
    let mut vis_end = 0usize;
    for i in 0..leafs.count {
        let a = leafs.at(i);
        let cvis: usize = rd(a + 36);
        let vis = if cvis == 0 { -1 } else { cvis.wrapping_sub(visdata) as i32 };
        let cluster: i32 = rd(a + 52);
        // Rows are read only where the engine has already read them: a leaf with a cluster is one of leafs
        // 1..=visleafs, whose rows `Mod_CalcPHS` decompressed at load (`mod_bmodel.c:3655-3682`).
        if vis >= 0 && cluster >= 0 && visdata != 0 {
            let len = mdump::vis_row_len_with(|k| Some(rd::<u8>(visdata + k)), vis as usize, visbytes).unwrap_or(0);
            vis_end = vis_end.max(vis as usize + len);
        }
        let parent = cx.index("leaf parent", &nodes, rd(a + 32));
        let firstmark = cx.index("leaf marksurface", &Arr { count: marks.count + 1, ..marks }, rd(a + 44));
        x.leafs.push(Leaf {
            contents: rd(a),
            minmaxs: [rd(a + 8), rd(a + 12), rd(a + 16), rd(a + 20), rd(a + 24), rd(a + 28)],
            parent,
            vis,
            firstmarksurface: firstmark,
            nummarksurfaces: rd(a + 48),
            cluster,
            ambient: rd(a + 56),
        });
    }
    x.visdata = (0..vis_end).map(|k| rd::<u8>(visdata + k)).collect();

    let clip_rec = |a: usize| ClipNode { planenum: rd(a), children: [rd(a + 4), rd(a + 6)] };
    if hull1.base != 0 {
        x.clipnodes1 = (0..hull1.count).map(|i| clip_rec(hull1.at(i))).collect();
    }
    if hull0.base != 0 {
        x.clipnodes0 = (0..hull0.count).map(|i| clip_rec(hull0.at(i))).collect();
    }

    // Textures first: texinfo and animation chains point at them.
    let mut tex_index: HashMap<usize, i32> = HashMap::new();
    let tex_ptrs: Vec<usize> = (0..textures.count).map(|i| rd(textures.at(i))).collect();
    for (i, &p) in tex_ptrs.iter().enumerate() {
        if p != 0 {
            tex_index.entry(p).or_insert(i as i32);
        }
    }
    let tex_ref = |cx: &mut Ctx, what: &str, p: usize| -> i32 {
        if p == 0 {
            -1
        } else {
            tex_index.get(&p).copied().unwrap_or_else(|| {
                cx.note(format!("{what}: texture pointer outside the model's texture list"));
                i32::MIN
            })
        }
    };
    for &p in &tex_ptrs {
        x.textures.push(if p == 0 {
            None
        } else {
            Some(Texture {
                name: rd(p),
                width: rd(p + 16),
                height: rd(p + 20),
                anim_total: rd(p + 32),
                anim_min: rd(p + 36),
                anim_max: rd(p + 40),
                anim_next: tex_ref(&mut cx, "anim_next", rd(p + 44)),
                alternate_anims: tex_ref(&mut cx, "alternate_anims", rd(p + 48)),
            })
        });
    }
    for i in 0..texinfo.count {
        let a = texinfo.at(i);
        let mut vecs = [0.0f32; 8];
        for (k, v) in vecs.iter_mut().enumerate() {
            *v = rd(a + 4 * k);
        }
        x.texinfo.push(TexInfo { vecs, texture: tex_ref(&mut cx, "texinfo", rd(a + 36)), flags: rd(a + 40), has_faceinfo: rd::<usize>(a + 32) != 0 });
    }
    for i in 0..surfaces.count {
        let a = surfaces.at(i);
        let info: usize = rd(a + 80);
        let samples: usize = rd(a + 84);
        let mut s = Surface {
            plane: cx.index("surface plane", &planes, rd(a + 4)),
            flags: rd(a + 8),
            firstedge: rd(a + 12),
            numedges: rd(a + 16),
            texturemins: [rd(a + 20), rd(a + 22)],
            extents: [rd(a + 24), rd(a + 26)],
            texinfo: cx.index("surface texinfo", &texinfo, rd(a + 44)),
            styles: rd(a + 60),
            samples: if samples == 0 || lightdata == 0 { -1 } else { samples.wrapping_sub(lightdata) as i32 },
            ..Surface::default()
        };
        if info != 0 {
            s.mins = v3(info);
            s.maxs = v3(info + 12);
            s.origin = v3(info + 24);
            if rd::<usize>(info + 36) != a {
                cx.note(format!("surface {i}: info->surf does not point back"));
            }
            let b: usize = rd(info + lay::EXTRA_BEVEL);
            if b != 0 {
                let n: i32 = rd(b + 4);
                let edges: usize = rd(b);
                let n = if edges == 0 { 0 } else { n.max(0) as usize };
                s.bevel = Some(Bevel {
                    contents: rd(b + 24),
                    origin: v3(b + 8),
                    radius: rd(b + 20),
                    edges: (0..n).map(|k| plane(edges + k * lay::PLANE)).collect(),
                });
            }
        } else {
            cx.note(format!("surface {i}: no extra data"));
        }
        x.surfaces.push(s);
    }
    x.vertexes = (0..vertexes.count).map(|i| v3(vertexes.at(i))).collect();
    x.edges = (0..edges.count).map(|i| [rd(edges.at(i)), rd(edges.at(i) + 2)]).collect();
    x.surfedges = (0..surfedges.count).map(|i| rd(surfedges.at(i))).collect();
    for i in 0..marks.count {
        let m = cx.index("marksurface", &surfaces, rd(marks.at(i)));
        x.marksurfaces.push(m);
    }
    let ents: usize = rd(world + lay::MODEL_ENTITIES);
    if ents != 0 {
        let mut k = 0;
        while rd::<u8>(ents + k) != 0 && k < 1 << 26 {
            k += 1;
        }
        x.entities = (0..k).map(|i| rd::<u8>(ents + i)).collect();
    }

    let area = get_headnode();
    if area != 0 {
        let tree = Arr { base: area, size: lay::AREANODE, count: lay::AREA_NODES };
        for i in 0..lay::AREA_NODES {
            let a = tree.at(i);
            let children = [cx.index("area child", &tree, rd(a + 8)), cx.index("area child", &tree, rd(a + 12))];
            d.areanodes.push(AreaNode { axis: rd(a), dist: rd(a + 4), children });
        }
    }

    let label = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty() && !v.contains('\n'));
    let map = String::from_utf8_lossy(&d.models[0].name).into_owned();
    d.info = vec![
        ("map".into(), map),
        ("reference".into(), label("CSRS_SPY_REFERENCE").unwrap_or_else(|| "unlabelled".into())),
        ("engine_sha256".into(), label("CSRS_SPY_ENGINE_SHA256").unwrap_or_else(|| "unknown".into())),
        ("gamelib_sha256".into(), label("CSRS_SPY_GAMELIB_SHA256").unwrap_or_else(|| "unknown".into())),
        ("leafs_dumped".into(), d.world.leafs.len().to_string()),
        ("visbytes".into(), visbytes.to_string()),
        ("anomalies".into(), cx.total.to_string()),
    ];
    for a in cx.anomalies {
        d.info.push(("anomaly".into(), a));
    }
    Ok(d)
}
