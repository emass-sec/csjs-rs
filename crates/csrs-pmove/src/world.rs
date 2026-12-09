// SPDX-License-Identifier: GPL-3.0-or-later
//! World queries: everything the movement code asks the engine (D12 world-query backends).
//!
//! [`World`] lists the queries ReGameDLL's movement code makes, in the form it makes them.
//! [`Callbacks`] implements it with the function pointers the host stored in `playermove_t`:
//! the C engine's (live) or pm-replay's (recorded answers). A native Rust collision backend (S4)
//! will be another implementation.
//!
//! Every query takes the player-move state, because the engine's answers depend on it (`usehull`,
//! the entity lists) and one query writes to it (`PM_StuckTouch` appends to the touch list).

use core::ffi::{c_char, c_int, c_void, CStr};

use crate::abi::{Hull, PhysEnt, PlayerMove, PmTrace, Trace, Vec3};

/// Which entity list a physent lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntList {
    Phys,
    Move,
    Vis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntRef {
    pub list: EntList,
    pub index: usize,
}

/// A clipping hull returned by `PM_HullForBsp`: the engine's pointer and its first clip node.
#[derive(Clone, Copy, Debug)]
pub struct HullRef {
    pub ptr: *mut c_void,
    pub firstclipnode: c_int,
}

/// Arguments of the console messages the movement code prints (all `%i`).
pub type ConArgs<'a> = &'a [c_int];

pub trait World {
    fn player_trace(&mut self, pm: &mut PlayerMove, start: Vec3, end: Vec3, trace_flags: c_int, ignore_pe: c_int) -> PmTrace;
    /// `PM_TestPlayerPosition`; `trace` is the optional out parameter.
    fn test_player_position(&mut self, pm: &mut PlayerMove, pos: Vec3, trace: Option<&mut PmTrace>) -> c_int;
    fn point_contents(&mut self, pm: &mut PlayerMove, p: Vec3, truecontents: Option<&mut c_int>) -> c_int;
    fn hull_point_contents(&mut self, pm: &mut PlayerMove, hull: HullRef, num: c_int, p: Vec3) -> c_int;
    fn hull_for_bsp(&mut self, pm: &mut PlayerMove, pe: EntRef, offset: &mut Vec3) -> HullRef;
    fn get_model_type(&mut self, pm: &mut PlayerMove, model: *mut c_void) -> c_int;
    fn get_model_bounds(&mut self, pm: &mut PlayerMove, model: *mut c_void, mins: &mut Vec3, maxs: &mut Vec3);
    fn trace_model(&mut self, pm: &mut PlayerMove, pe: EntRef, start: Vec3, end: Vec3, trace: &mut Trace) -> f32;
    fn stuck_touch(&mut self, pm: &mut PlayerMove, hitent: c_int, trace: &mut PmTrace);
    /// `PM_TraceTexture`: the texture name's first bytes, NUL-padded, or `None` for a null pointer.
    fn trace_texture(&mut self, pm: &mut PlayerMove, ground: c_int, start: Vec3, end: Vec3) -> Option<[u8; 32]>;
    /// `PM_Info_ValueForKey(pm->physinfo, key)`: the first byte of the value.
    fn physinfo_value_first_byte(&mut self, pm: &mut PlayerMove, key: &CStr) -> u8;
    fn random_long(&mut self, pm: &mut PlayerMove, lo: c_int, hi: c_int) -> c_int;
    fn sys_float_time(&mut self, pm: &mut PlayerMove) -> f64;
    #[allow(clippy::too_many_arguments)] // `PM_PlaySound`'s own arguments
    fn play_sound(&mut self, pm: &mut PlayerMove, channel: c_int, sample: &CStr, volume: f32, attenuation: f32, flags: c_int, pitch: c_int);
    fn con_printf(&mut self, pm: &mut PlayerMove, fmt: &CStr, args: ConArgs);
    fn con_dprintf(&mut self, pm: &mut PlayerMove, fmt: &CStr, args: ConArgs);
    /// `COM_LoadFile`: an opaque file handle (null when missing) and its length.
    fn load_file(&mut self, pm: &mut PlayerMove, path: &CStr, usehunk: c_int, length: &mut c_int) -> *mut u8;
    /// `memfgets` into `buf` (at most `buf.len() - 1` bytes plus a NUL); false at the end.
    fn memfgets(&mut self, pm: &mut PlayerMove, file: *mut u8, size: c_int, pos: &mut c_int, buf: &mut [u8]) -> bool;
    fn free_file(&mut self, pm: &mut PlayerMove, file: *mut u8);
}

/// The host's callbacks in `playermove_t`.
///
/// The callbacks may read and write the player-move struct through the host's own pointer:
/// pm-replay checks `usehull` and the entity pointers, and `PM_StuckTouch` appends to the touch
/// list. Before each call the struct's address is exposed (`expose_provenance`), so under Rust's
/// memory model the host's accesses count as derived from the `&mut PlayerMove` the call was given,
/// and the compiler cannot keep fields in registers across the call.
pub struct Callbacks(());

impl Callbacks {
    /// # Safety
    /// Every callback the movement code uses must be set in the struct and behave like the engine's.
    pub unsafe fn new() -> Self {
        Callbacks(())
    }
}

#[inline(always)]
fn expose(pm: &mut PlayerMove) -> *mut PlayerMove {
    let p: *mut PlayerMove = pm;
    core::hint::black_box(p.expose_provenance());
    p
}

fn physent_ptr(pm: &mut PlayerMove, r: EntRef) -> *mut PhysEnt {
    let p = expose(pm);
    // SAFETY: `p` comes from a live `&mut PlayerMove`; the index is bounds-checked by the slice.
    unsafe {
        match r.list {
            EntList::Phys => (&mut (*p).physents[r.index]) as *mut PhysEnt,
            EntList::Move => (&mut (*p).moveents[r.index]) as *mut PhysEnt,
            EntList::Vis => (&mut (*p).visents[r.index]) as *mut PhysEnt,
        }
    }
}

macro_rules! cb {
    ($pm:expr, $name:ident) => {
        $pm.$name.expect(concat!("playermove_t callback not set: ", stringify!($name)))
    };
}

impl World for Callbacks {
    fn player_trace(&mut self, pm: &mut PlayerMove, mut start: Vec3, mut end: Vec3, trace_flags: c_int, ignore_pe: c_int) -> PmTrace {
        let f = cb!(pm, PM_PlayerTrace);
        expose(pm);
        unsafe { f(start.as_mut_ptr(), end.as_mut_ptr(), trace_flags, ignore_pe) }
    }
    fn test_player_position(&mut self, pm: &mut PlayerMove, mut pos: Vec3, trace: Option<&mut PmTrace>) -> c_int {
        let f = cb!(pm, PM_TestPlayerPosition);
        expose(pm);
        let t = trace.map_or(core::ptr::null_mut(), |t| t as *mut PmTrace);
        unsafe { f(pos.as_mut_ptr(), t) }
    }
    fn point_contents(&mut self, pm: &mut PlayerMove, mut p: Vec3, truecontents: Option<&mut c_int>) -> c_int {
        let f = cb!(pm, PM_PointContents);
        expose(pm);
        let t = truecontents.map_or(core::ptr::null_mut(), |t| t as *mut c_int);
        unsafe { f(p.as_mut_ptr(), t) }
    }
    fn hull_point_contents(&mut self, pm: &mut PlayerMove, hull: HullRef, num: c_int, mut p: Vec3) -> c_int {
        let f = cb!(pm, PM_HullPointContents);
        expose(pm);
        unsafe { f(hull.ptr as *mut Hull, num, p.as_mut_ptr()) }
    }
    fn hull_for_bsp(&mut self, pm: &mut PlayerMove, pe: EntRef, offset: &mut Vec3) -> HullRef {
        let f = cb!(pm, PM_HullForBsp);
        let pe = physent_ptr(pm, pe);
        let ptr = unsafe { f(pe, offset.as_mut_ptr()) };
        // The C code dereferences the result unchecked (`hull->firstclipnode`).
        let firstclipnode = unsafe { (*(ptr as *const Hull)).firstclipnode };
        HullRef { ptr, firstclipnode }
    }
    // An opaque engine handle, passed back to the engine unchanged and never dereferenced here.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn get_model_type(&mut self, pm: &mut PlayerMove, model: *mut c_void) -> c_int {
        let f = cb!(pm, PM_GetModelType);
        expose(pm);
        unsafe { f(model) }
    }
    // An opaque engine handle, passed back to the engine unchanged and never dereferenced here.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn get_model_bounds(&mut self, pm: &mut PlayerMove, model: *mut c_void, mins: &mut Vec3, maxs: &mut Vec3) {
        let f = cb!(pm, PM_GetModelBounds);
        expose(pm);
        unsafe { f(model, mins.as_mut_ptr(), maxs.as_mut_ptr()) }
    }
    fn trace_model(&mut self, pm: &mut PlayerMove, pe: EntRef, mut start: Vec3, mut end: Vec3, trace: &mut Trace) -> f32 {
        let f = cb!(pm, PM_TraceModel);
        let pe = physent_ptr(pm, pe);
        unsafe { f(pe, start.as_mut_ptr(), end.as_mut_ptr(), trace) }
    }
    fn stuck_touch(&mut self, pm: &mut PlayerMove, hitent: c_int, trace: &mut PmTrace) {
        let f = cb!(pm, PM_StuckTouch);
        expose(pm);
        unsafe { f(hitent, trace) }
    }
    fn trace_texture(&mut self, pm: &mut PlayerMove, ground: c_int, mut start: Vec3, mut end: Vec3) -> Option<[u8; 32]> {
        let f = cb!(pm, PM_TraceTexture);
        expose(pm);
        let p = unsafe { f(ground, start.as_mut_ptr(), end.as_mut_ptr()) };
        if p.is_null() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, o) in out.iter_mut().enumerate() {
            let c = unsafe { *p.add(i) } as u8;
            if c == 0 {
                break;
            }
            *o = c;
        }
        Some(out)
    }
    fn physinfo_value_first_byte(&mut self, pm: &mut PlayerMove, key: &CStr) -> u8 {
        let f = cb!(pm, PM_Info_ValueForKey);
        let p = expose(pm);
        let v = unsafe { f((*p).physinfo.as_ptr(), key.as_ptr()) };
        unsafe { *v as u8 }
    }
    fn random_long(&mut self, pm: &mut PlayerMove, lo: c_int, hi: c_int) -> c_int {
        let f = cb!(pm, RandomLong);
        expose(pm);
        unsafe { f(lo, hi) }
    }
    fn sys_float_time(&mut self, pm: &mut PlayerMove) -> f64 {
        let f = cb!(pm, Sys_FloatTime);
        expose(pm);
        unsafe { f() }
    }
    fn play_sound(&mut self, pm: &mut PlayerMove, channel: c_int, sample: &CStr, volume: f32, attenuation: f32, flags: c_int, pitch: c_int) {
        let f = cb!(pm, PM_PlaySound);
        expose(pm);
        unsafe { f(channel, sample.as_ptr(), volume, attenuation, flags, pitch) }
    }
    fn con_printf(&mut self, pm: &mut PlayerMove, fmt: &CStr, args: ConArgs) {
        let f = cb!(pm, Con_Printf);
        expose(pm);
        con(f, fmt, args)
    }
    fn con_dprintf(&mut self, pm: &mut PlayerMove, fmt: &CStr, args: ConArgs) {
        let f = cb!(pm, Con_DPrintf);
        expose(pm);
        con(f, fmt, args)
    }
    fn load_file(&mut self, pm: &mut PlayerMove, path: &CStr, usehunk: c_int, length: &mut c_int) -> *mut u8 {
        let f = cb!(pm, COM_LoadFile);
        expose(pm);
        unsafe { f(path.as_ptr() as *mut c_char, usehunk, length) }
    }
    // An opaque engine handle, passed back to the engine unchanged and never dereferenced here.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn memfgets(&mut self, pm: &mut PlayerMove, file: *mut u8, size: c_int, pos: &mut c_int, buf: &mut [u8]) -> bool {
        let f = cb!(pm, memfgets);
        expose(pm);
        !unsafe { f(file, size, pos, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) }.is_null()
    }
    // An opaque engine handle, passed back to the engine unchanged and never dereferenced here.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn free_file(&mut self, pm: &mut PlayerMove, file: *mut u8) {
        let f = cb!(pm, COM_FreeFile);
        expose(pm);
        unsafe { f(file as *mut c_void) }
    }
}

fn con(f: crate::abi::FnConPrintf, fmt: &CStr, args: ConArgs) {
    unsafe {
        match *args {
            [] => f(fmt.as_ptr()),
            [a] => f(fmt.as_ptr(), a),
            [a, b] => f(fmt.as_ptr(), a, b),
            _ => f(fmt.as_ptr()),
        }
    }
}
