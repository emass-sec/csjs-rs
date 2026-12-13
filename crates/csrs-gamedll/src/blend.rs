// SPDX-License-Identifier: GPL-3.0-or-later
//! The game library's bone setup, for the engine's hitbox traces (S4 M3, decision G3).
//!
//! The C engine asks the game library for `Server_GetBlendingInterface` once it has loaded it
//! (`Mod_InitStudioAPI`, `mod_studio.c:1250-1265`, called from `SV_LoadProgs`, `sv_game.c:5301`). It passes its
//! studio callbacks (`server_studio_api_t`: `Mem_Calloc`, `Cache_Check`, `LoadCacheFile`, `Mod_Extradata`,
//! `mod_studio.c:1234-1240`) and two arrays it owns: the entity's rotation matrix and the bone matrices
//! (`studio_transform`, `studio_bones[MAXSTUDIOBONES]`, `mod_studio.c:47-50`). ReGameDLL keeps all four pointers in
//! globals (`dlls/animation.cpp:527-544`). When a hitbox trace needs bones, the engine calls the interface's
//! `SV_StudioSetupBones` with the entity's `model_t` (`mod_studio.c:400`); the game reads the model through
//! `Mod_Extradata`, writes the matrices into the engine's array, and the engine reads them back.
//!
//! Here the adapter owns the same memory for the process (rule 7): the arrays, the callback table, and one
//! `model_t`-sized block per studio model path (only its name is filled; ReGameDLL's `model_t` layout,
//! `engine/model.h:204-247`, is 396 bytes on i386, and the game writes one field of it, `submodels`, for models
//! whose animations live in other files, `animation.cpp:697-704`). [`GameBones`] is the engine's
//! [`Bones`] source: it finds the model's block, calls the game, and copies `numbones` matrices out.
//!
//! The FFI invariants: the adapter's borrow is released before C runs (the game may call engine slots from its
//! bone setup: `ENTINDEX` and `INDEXENT` for the gait yaw, `animation.cpp:1180-1184`); every pointer C keeps lives
//! as long as the process; the callbacks check every pointer they are given against what the adapter handed out.
//! `LoadCacheFile` (animations in separate files: `hostage.mdl` in Counter-Strike's data) fails stop: it needs the
//! engine's files while the engine is inside a query, which the adapter cannot reach yet.

use core::ffi::{c_char, c_int, c_void};
use core::ptr::NonNull;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::collections::BTreeMap;

use csrs_abi::types::Edict;
use csrs_world::studio::{BoneMatrix, BoneRequest, Bones, MAX_STUDIO_BONES};
use csrs_world::Error;

use crate::adapter::{self, CBox};
use crate::region;
use crate::report;

/// `SV_BLENDING_INTERFACE_VERSION` (`common/r_studioint.h:137`).
const VERSION: c_int = 1;
/// `sizeof(model_t)` in ReGameDLL's own header on i386 (`engine/model.h:204-247`): name[64], 15 ints, floats and
/// pointers to `submodels` at 128, then 19 more to `hulls` at 212, four 40-byte `hull_t`s, five more fields and the
/// `cache_user_t`.
const MODEL_T_SIZE: usize = 396;
/// `model_t::name` (`MAX_MODEL_NAME`, 64 bytes, NUL-terminated).
const MODEL_NAME: usize = 64;
/// `model_t::type` and `mod_studio` (`engine/model.h:194-201`).
const MODEL_TYPE: usize = 72;
const MOD_STUDIO: i32 = 3;
/// `studiohdr_t::numbones`.
const HDR_NUMBONES: usize = 140;

/// `Server_GetBlendingInterface(version, &interface, studio_api, rotation, bones)`.
pub type GetBlending = unsafe extern "C" fn(c_int, *mut *mut BlendApi, *mut ServerStudioApi, *mut f32, *mut f32) -> c_int;
type SetupBones = unsafe extern "C" fn(*mut c_void, f32, c_int, *const f32, *const f32, *const u8, *const u8, c_int, *const Edict);

/// `sv_blending_interface_t` (`common/r_studioint.h:139-145`).
#[repr(C)]
pub struct BlendApi {
    version: c_int,
    setup_bones: Option<SetupBones>,
}

/// `server_studio_api_t` (`common/r_studioint.h:126-135`).
#[repr(C)]
pub struct ServerStudioApi {
    mem_calloc: Option<unsafe extern "C" fn(c_int, usize) -> *mut c_void>,
    cache_check: Option<unsafe extern "C" fn(*mut CacheUser) -> *mut c_void>,
    load_cache_file: Option<unsafe extern "C" fn(*const c_char, *mut CacheUser)>,
    mod_extradata: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
}

/// `cache_user_t`: one pointer.
#[repr(C)]
pub struct CacheUser {
    data: *mut c_void,
}

/// One zeroed block C holds a pointer into (16-byte aligned, as `Mem_Calloc`), freed only with the adapter: never under a
/// real library (rule 7).
struct Block {
    ptr: NonNull<u8>,
    layout: Layout,
}

impl Block {
    fn zeroed(size: usize) -> Block {
        let layout = Layout::from_size_align(size.max(1), 16).expect("block layout");
        // SAFETY: a non-zero size.
        let ptr = NonNull::new(unsafe { alloc_zeroed(layout) }).unwrap_or_else(|| std::alloc::handle_alloc_error(layout));
        Block { ptr, layout }
    }
    fn as_ptr(&self) -> *mut u8 {
        self.ptr.as_ptr()
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: allocated in `zeroed` with this layout.
        unsafe { dealloc(self.ptr.as_ptr(), self.layout) }
    }
}

/// The adapter's blending state, in [`adapter::Adapter::blend`].
pub(crate) struct Blend {
    /// The game's interface (its own static table), or null when it has none.
    api: *const BlendApi,
    studio: CBox<ServerStudioApi>,
    rotation: CBox<BoneMatrix>,
    bones: CBox<[BoneMatrix; MAX_STUDIO_BONES]>,
    /// `model_t` blocks by lowercase path, each with its extradata (the model file's bytes, from the C heap's studio
    /// blocks that `GetModelPtr` also answers from).
    models: BTreeMap<String, (*mut u8, *mut u8)>,
    /// The engine's studio ids for this map: the `model_t` block each names.
    ids: Vec<Option<*mut u8>>,
    /// `Mem_Calloc` blocks, by address, with their sizes: what `Cache_Check` accepts.
    calloc: BTreeMap<usize, Block>,
    model_blocks: Vec<Block>,
}

impl Blend {
    pub(crate) fn new() -> Blend {
        let studio: CBox<ServerStudioApi> = CBox::zeroed();
        // SAFETY: the adapter's own zeroed table, not yet published.
        unsafe {
            studio.as_ptr().write(ServerStudioApi { mem_calloc: Some(mem_calloc), cache_check: Some(cache_check), load_cache_file: Some(load_cache_file), mod_extradata: Some(mod_extradata) });
        }
        Blend { api: core::ptr::null(), studio, rotation: CBox::zeroed(), bones: CBox::zeroed(), models: BTreeMap::new(), ids: Vec::new(), calloc: BTreeMap::new(), model_blocks: Vec::new() }
    }

    /// Whether the game gave an interface.
    pub(crate) fn active(&self) -> bool {
        !self.api.is_null()
    }
}

/// `Mod_InitStudioAPI`: asks the library for its interface with the adapter's table and arrays. Called once, after
/// the entity API, with nothing lent (ReGameDLL's only copies the pointers). `true` when the game gave one with a
/// bone setup function.
pub(crate) fn init(get: GetBlending) -> bool {
    let Some((studio, rotation, bones)) = adapter::with(|a| (a.blend.studio.as_ptr(), a.blend.rotation.as_ptr(), a.blend.bones.as_ptr())) else { return false };
    let mut api: *mut BlendApi = core::ptr::null_mut();
    // SAFETY: the export's C signature; every pointer is the adapter's process-lifetime memory (rule 7), the arrays
    // of the C engine's shapes (`matrix3x4` and `matrix3x4[MAXSTUDIOBONES]`).
    let ok = crate::active::nothing_lent(|| unsafe { get(VERSION, &mut api, studio, rotation.cast(), bones.cast()) });
    // SAFETY: a non-null interface is the game's static table.
    let usable = ok != 0 && !api.is_null() && unsafe { (*api).setup_bones.is_some() };
    if usable {
        adapter::with(|a| a.blend.api = api);
    }
    report::trace(&format!("Server_GetBlendingInterface: {}", if usable { "the game's bone setup" } else { "none" }));
    usable
}

/// The engine's bone source when the game gave a blending interface.
#[derive(Debug, Default)]
pub struct GameBones;

impl Bones for GameBones {
    fn model_registered(&self, id: u32, path: &str, file: Option<&[u8]>) {
        adapter::with(|a| {
            let key = path.to_ascii_lowercase();
            let model = match a.blend.models.get(&key) {
                Some(&(m, _)) => Some(m),
                None => {
                    let data = a.heap.mem.studio(path, || file.and_then(crate::engfuncs::studio_extradata).map(<[u8]>::to_vec));
                    let block = Block::zeroed(MODEL_T_SIZE);
                    let m = block.as_ptr();
                    let name = path.as_bytes();
                    // SAFETY: the adapter's own zeroed block of `MODEL_T_SIZE` bytes, not yet published.
                    unsafe {
                        core::ptr::copy_nonoverlapping(name.as_ptr(), m, name.len().min(MODEL_NAME - 1));
                        m.add(MODEL_TYPE).cast::<i32>().write_unaligned(MOD_STUDIO);
                    }
                    a.blend.model_blocks.push(block);
                    // A model whose file is not a studio model's (or that was built in memory) has no extradata: the game
                    // would read through null, so it is never asked (`setup_bones` refuses).
                    (!data.is_null()).then(|| {
                        a.blend.models.insert(key, (m, data));
                        m
                    })
                }
            };
            let i = id as usize;
            if a.blend.ids.len() <= i {
                a.blend.ids.resize(i + 1, None);
            }
            a.blend.ids[i] = model;
        });
    }

    fn setup_bones(&self, req: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
        let (api, model, data, bones) = adapter::with(|a| {
            let m = a.blend.ids.get(req.model.id as usize).copied().flatten();
            let data = m.and_then(|m| a.blend.models.values().find(|(b, _)| *b == m).map(|&(_, d)| d));
            (a.blend.api, m, data, a.blend.bones.as_ptr())
        })
        .ok_or(Error::Unsupported("studio hitbox trace without the game library"))?;
        if api.is_null() {
            return Err(Error::Unsupported("studio hitbox trace: the game library has no blending interface"));
        }
        let (Some(model), Some(data)) = (model, data) else {
            return Err(Error::Unsupported("studio hitbox trace on a model without its file"));
        };
        // SAFETY: `data` is the model's extradata block, at least a studio header long (`studio_extradata`).
        let numbones = unsafe { data.add(HDR_NUMBONES).cast::<i32>().read_unaligned() }.clamp(0, MAX_STUDIO_BONES as i32) as usize;
        let edict = match req.edict {
            Some(i) => {
                let r = region::current();
                let i = i as usize;
                if !r.is_valid(i) {
                    return Err(Error::Malformed("bone setup for an entity that is not in use"));
                }
                r.ptr(i).cast_const()
            }
            None => core::ptr::null(),
        };
        report::bone_setup();
        let (angles, origin, controller, blending) = (req.angles, req.origin, req.controller, req.blending);
        // SAFETY: the game's function from its interface. Every pointer is valid for the call: the model block and
        // extradata are the adapter's for the process; the vectors and bytes are locals the game only reads
        // (C passes the entity's own fields, `mod_studio.c:400`, read the same way); the edict is a record in use.
        // No adapter borrow is held: the game may call engine slots.
        unsafe {
            let f = (*api).setup_bones.expect("checked at init");
            f(model.cast(), req.frame, req.sequence, angles.as_ptr(), origin.as_ptr(), controller.as_ptr(), blending.as_ptr(), req.ibone, edict);
        }
        // SAFETY: the adapter's array, written by the game during the call above; nothing else writes it.
        let all = unsafe { &*bones };
        Ok(all[..numbones].to_vec())
    }
}

// ---- server_studio_api_t ----

/// `Mod_Calloc` (`model.c:544-553`): `number * size` zeroed bytes after a `cache_user_t` whose `data` points at the
/// block itself (so it is never null); null for a non-positive count or size. Kept for the process (C frees the pool
/// at a map change; ReGameDLL notes the leak itself, `animation.cpp:702`).
unsafe extern "C" fn mem_calloc(number: c_int, size: usize) -> *mut c_void {
    crate::engfuncs::guard("server_studio_api_t::Mem_Calloc", core::ptr::null_mut(), || {
        if number <= 0 || size == 0 {
            return core::ptr::null_mut();
        }
        let Some(n) = (number as usize).checked_mul(size).and_then(|n| n.checked_add(core::mem::size_of::<CacheUser>())) else {
            return core::ptr::null_mut();
        };
        let block = Block::zeroed(n);
        let p = block.as_ptr().cast::<c_void>();
        // SAFETY: the new block holds at least one `cache_user_t`.
        unsafe { p.cast::<CacheUser>().write(CacheUser { data: p }) };
        adapter::with(|a| a.blend.calloc.insert(p as usize, block));
        p
    })
}

/// `Mod_CacheCheck` (`model.c:561-570`): `data` when it is a block of the studio cache (`Mem_IsAllocatedExt`), else
/// null.
unsafe extern "C" fn cache_check(c: *mut CacheUser) -> *mut c_void {
    crate::engfuncs::guard("server_studio_api_t::Cache_Check", core::ptr::null_mut(), || {
        if c.is_null() {
            return core::ptr::null_mut();
        }
        // SAFETY: the game's `cache_user_t`, inside a block it was given (`Mem_Calloc`).
        let data = unsafe { (*c).data };
        let known = adapter::with(|a| a.blend.calloc.contains_key(&(data as usize))).unwrap_or(false);
        if data.is_null() || !known {
            core::ptr::null_mut()
        } else {
            data
        }
    })
}

/// `Mod_LoadCacheFile` (`model.c:578-598`): fails stop (see the module comment).
unsafe extern "C" fn load_cache_file(_filename: *const c_char, _cu: *mut CacheUser) {
    eprintln!("csrs-gamedll: the game's bone setup asked for an animation file (server_studio_api_t::LoadCacheFile), which the adapter does not implement; stopping");
    std::process::abort()
}

/// `Mod_StudioExtradata` (`mod_studio.c:239-244`): the model's file bytes for a studio `model_t` the adapter made,
/// else null.
unsafe extern "C" fn mod_extradata(model: *mut c_void) -> *mut c_void {
    crate::engfuncs::guard("server_studio_api_t::Mod_Extradata", core::ptr::null_mut(), || {
        let m = model.cast::<u8>();
        adapter::with(|a| a.blend.models.values().find(|(b, _)| *b == m).map(|&(_, d)| d.cast::<c_void>()))
            .flatten()
            .unwrap_or(core::ptr::null_mut())
    })
}
