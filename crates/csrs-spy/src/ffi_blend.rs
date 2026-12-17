// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: the **studio bone oracle** (S4 task 4, part 2). The engine asks the game library for its
//! blending interface (`Server_GetBlendingInterface`, looked up by name in the game library, `mod_studio.c:1250-1270`);
//! ReGameDLL has one (`dlls/animation.cpp:527`) and computes every studio model's bones there, with private player
//! state. The spy exports the name too, forwards to ReGameDLL, and hands the engine a table whose
//! `SV_StudioSetupBones` calls ReGameDLL's and then, while a random-query session runs (`set_recording`), copies the
//! bone matrices it wrote into the engine's array. Each call becomes a `STUDIO_BONES` record (`wqr::BonesRec`),
//! written into the stream just before the query whose engine call caused it (`take_pending`).
//! Without a real interface (another game library) the export returns 0, as a missing one does.

use core::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::ffi::real;
use crate::wqr::BonesRec;

/// `MAXSTUDIOBONES` (`engine/studio.h`).
const MAX_BONES: usize = 128;
/// `studiohdr_t::numbones` (offset measured from `engine/studio.h`: 8 int fields and 5 vectors before it).
const HDR_NUMBONES: usize = 140;
/// `server_studio_api_t::Mod_Extradata`, the fourth pointer.
const API_MOD_EXTRADATA: usize = 12;
/// `edict_t` on i386 (`crates/csrs-abi`).
const EDICT_SIZE: usize = 804;

type SetupBones = unsafe extern "C" fn(*mut c_void, f32, c_int, *const f32, *const f32, *const u8, *const u8, c_int, *const c_void);

/// `sv_blending_interface_t`: version, then `SV_StudioSetupBones`.
#[repr(C)]
pub struct BlendApi {
    version: c_int,
    setup_bones: SetupBones,
}

static REAL_API: AtomicUsize = AtomicUsize::new(0);
static STUDIO_API: AtomicUsize = AtomicUsize::new(0);
static BONES: AtomicUsize = AtomicUsize::new(0);
static EDICT0: AtomicUsize = AtomicUsize::new(0);
static RECORDING: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Vec<BonesRec>> = Mutex::new(Vec::new());
static mut WRAP: BlendApi = BlendApi { version: 0, setup_bones };

#[no_mangle]
pub unsafe extern "C" fn Server_GetBlendingInterface(version: c_int, pp: *mut *mut BlendApi, pstudio: *mut c_void, rotation: *mut f32, bones: *mut f32) -> c_int {
    let f = real(c"Server_GetBlendingInterface");
    if f.is_null() {
        return 0;
    }
    let f: unsafe extern "C" fn(c_int, *mut *mut BlendApi, *mut c_void, *mut f32, *mut f32) -> c_int = core::mem::transmute(f);
    let ok = f(version, pp, pstudio, rotation, bones);
    if ok != 0 && !pp.is_null() && !(*pp).is_null() {
        REAL_API.store(*pp as usize, Ordering::Relaxed);
        STUDIO_API.store(pstudio as usize, Ordering::Relaxed);
        BONES.store(bones as usize, Ordering::Relaxed);
        let w = core::ptr::addr_of_mut!(WRAP);
        (*w).version = (**pp).version;
        *pp = w;
    }
    ok
}

/// Starts or stops recording; starting drops whatever was pending. `edict0` is the engine's first edict, to turn
/// edict pointers into indices.
pub fn set_recording(on: bool, edict0: usize) {
    EDICT0.store(edict0, Ordering::Relaxed);
    if let Ok(mut p) = PENDING.lock() {
        p.clear();
    }
    RECORDING.store(on, Ordering::Relaxed);
}

/// The records made since the last call, in call order.
pub fn take_pending() -> Vec<BonesRec> {
    PENDING.lock().map(|mut p| core::mem::take(&mut *p)).unwrap_or_default()
}

unsafe fn cstr64(p: *const u8) -> Vec<u8> {
    let s = core::slice::from_raw_parts(p, 64);
    s[..s.iter().position(|&b| b == 0).unwrap_or(64)].to_vec()
}

unsafe extern "C" fn setup_bones(model: *mut c_void, frame: f32, sequence: c_int, angles: *const f32, origin: *const f32, controller: *const u8, blending: *const u8, ibone: c_int, edict: *const c_void) {
    let api = REAL_API.load(Ordering::Relaxed) as *const BlendApi;
    if api.is_null() {
        return;
    }
    ((*api).setup_bones)(model, frame, sequence, angles, origin, controller, blending, ibone, edict);
    let calllog = crate::ffi_calllog::on();
    if !(RECORDING.load(Ordering::Relaxed) || calllog) || model.is_null() {
        return;
    }
    let v3 = |p: *const f32| if p.is_null() { [f32::NAN; 3] } else { [*p, *p.add(1), *p.add(2)] };
    let numbones = {
        let sapi = STUDIO_API.load(Ordering::Relaxed);
        let extradata: unsafe extern "C" fn(*mut c_void) -> *const u8 = core::mem::transmute(core::ptr::read_unaligned((sapi + API_MOD_EXTRADATA) as *const usize));
        let hdr = if sapi == 0 { core::ptr::null() } else { extradata(model) };
        if hdr.is_null() { 0 } else { core::ptr::read_unaligned(hdr.add(HDR_NUMBONES) as *const i32).clamp(0, MAX_BONES as i32) as usize }
    };
    let edict_ptr = edict;
    let e0 = EDICT0.load(Ordering::Relaxed);
    let edict = match (edict as usize).checked_sub(e0) {
        _ if edict.is_null() => -1,
        Some(off) if e0 != 0 && off % EDICT_SIZE == 0 => (off / EDICT_SIZE) as i32,
        _ => -2, // not an edict of the array: recorded as unknown
    };
    let bones_ptr = BONES.load(Ordering::Relaxed) as *const f32;
    let bones = if bones_ptr.is_null() { Vec::new() } else { core::slice::from_raw_parts(bones_ptr, numbones * 12).to_vec() };
    // S4-R R8: an entity's bones in the call log (`blend.SetupBones`), where they decide a hitbox trace; the same line
    // as csrs-gamedll's animtrace writes on the Rust server.
    // The edict base above is known only while a query session records; the call log asks the engine.
    let index = if calllog && !edict_ptr.is_null() { crate::ffi_calllog::index_of(edict_ptr.cast()) } else { 0 };
    if calllog && index > 0 {
        let edict = index;
        let mut j = crate::calllog::J::default();
        let list = |v: &[f32]| format!("[{}]", v.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(","));
        j.i("e", edict).s("model", Some(&cstr64(model as *const u8))).i("seq", sequence).f("frame", frame);
        j.raw("ang", &list(&v3(angles))).raw("org", &list(&v3(origin)));
        j.raw("bl", &format!("{:?}", if blending.is_null() { [0; 2] } else { *(blending as *const [u8; 2]) }));
        j.raw("bones", &list(&bones));
        crate::ffi_calllog::leaf("blend.SetupBones", &j, &crate::calllog::J::default());
    }
    if !RECORDING.load(Ordering::Relaxed) {
        return;
    }
    let rec = BonesRec {
        model: cstr64(model as *const u8), // `model_t::name` is the first field
        frame,
        sequence,
        angles: v3(angles),
        origin: v3(origin),
        controller: if controller.is_null() { [0; 4] } else { *(controller as *const [u8; 4]) },
        blending: if blending.is_null() { [0; 2] } else { *(blending as *const [u8; 2]) },
        ibone,
        edict,
        bones,
    };
    if let Ok(mut p) = PENDING.lock() {
        p.push(rec);
    }
}
