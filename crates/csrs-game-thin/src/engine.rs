// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine side of the boundary: every call into `enginefuncs_t` and every access to engine
//! memory (`edict_t`, `globalvars_t`, registered cvars) goes through this module. It is one of the
//! two places with `unsafe` code; the other is the export layer in `lib.rs`.
//!
//! Rules kept here:
//! - Strings passed to the engine are built as `CString` (an interior NUL truncates); strings from
//!   the engine are copied out at once (`cstr_bytes`), with a length cap.
//! - No Rust reference to engine memory is held across a call into the engine: entity fields are
//!   read and written through short closures (`EdictPtr::read` / `EdictPtr::write`).
//! - Variadic engine functions are always called with a `"%s"` format, so text that came from the
//!   network can never act as a format string.
//! - A missing table entry is treated as "the engine does not provide it": the call does nothing
//!   and returns a neutral value. The reference engine fills every entry.

use core::ffi::{c_char, c_int, CStr};
use core::ptr::NonNull;
use std::ffi::CString;
use std::sync::OnceLock;

use csrs_abi::consts::{AT_CONSOLE, AT_ERROR, AT_WARNING};
use csrs_abi::{Cvar, Edict, EngineFuncs, EntVars, GlobalVars, StringT, Vec3};

/// Longest string copied out of engine memory (info strings are 256 bytes, console lines 1 KiB).
const MAX_ENGINE_STRING: usize = 4096;

pub struct Engine {
    f: EngineFuncs,
    globals: NonNull<GlobalVars>,
}

// SAFETY: the engine calls the game library from one thread only (the Xash3D server loop), and the
// table is copied once at load. The pointers are never used from another thread.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Called once from `GiveFnptrsToDll`. Returns false if the arguments are unusable.
///
/// # Safety
/// `funcs` must point to a complete `enginefuncs_t`; `globals` must stay valid for the life of
/// the library (both are the engine's own statics).
pub unsafe fn install(funcs: *const EngineFuncs, globals: *mut GlobalVars) -> bool {
    let (Some(f), Some(g)) = (funcs.as_ref(), NonNull::new(globals)) else { return false };
    ENGINE.set(Engine { f: *f, globals: g }).is_ok()
}

pub fn engine() -> Option<&'static Engine> {
    ENGINE.get()
}

fn cstring(s: &str) -> CString {
    let bytes: Vec<u8> = s.bytes().take_while(|&b| b != 0).collect();
    CString::new(bytes).unwrap_or_default()
}

/// Copies a NUL-terminated string out of engine memory (lossy UTF-8, capped).
///
/// # Safety
/// `p` is null or points to a NUL-terminated string that stays valid during the call.
pub unsafe fn cstr_bytes(p: *const c_char) -> Vec<u8> {
    if p.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut q = p;
    while out.len() < MAX_ENGINE_STRING {
        let b = *q as u8;
        if b == 0 {
            break;
        }
        out.push(b);
        q = q.add(1);
    }
    out
}

/// # Safety
/// As for [`cstr_bytes`].
pub unsafe fn cstr_string(p: *const c_char) -> String {
    String::from_utf8_lossy(&cstr_bytes(p)).into_owned()
}

/// A PVS or PAS bit set owned by the engine: from `pfnSetFatPVS`/`pfnSetFatPAS`, or the `set`
/// argument the engine passes to `AddToFullPack`. Null means "no set" (everything visible).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VisSet(*mut u8);

impl VisSet {
    /// # Safety
    /// `p` must be null or a visibility set the engine handed to the library for this frame.
    pub unsafe fn from_engine(p: *mut u8) -> Self {
        VisSet(p)
    }
    pub fn raw(self) -> *mut u8 {
        self.0
    }
}

/// An `edict_t` handed to the library by the engine: non-null, and its index checked against
/// `globalvars_t::maxEntities` at creation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdictPtr {
    ptr: NonNull<Edict>,
    index: i32,
}

impl EdictPtr {
    /// Reads a field set of the entity. The closure must not call the engine.
    pub fn read<R>(&self, f: impl FnOnce(&EntVars) -> R) -> R {
        // SAFETY: the pointer came from the engine in the current call and was range-checked; the
        // engine is single-threaded and does not run while the closure does.
        f(unsafe { &(*self.ptr.as_ptr()).v })
    }
    /// Writes fields of the entity. The closure must not call the engine.
    pub fn write<R>(&self, f: impl FnOnce(&mut EntVars) -> R) -> R {
        // SAFETY: as in `read`; no other Rust reference to this edict exists during the closure.
        f(unsafe { &mut (*self.ptr.as_ptr()).v })
    }
    pub fn index(&self) -> i32 {
        self.index
    }
    pub fn is_free(&self) -> bool {
        // SAFETY: as in `read`.
        unsafe { (*self.ptr.as_ptr()).free != 0 }
    }
    pub fn raw(&self) -> *mut Edict {
        self.ptr.as_ptr()
    }
}

/// One argument of a user message (`pfnWrite*`).
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Byte(i32),
    Char(i32),
    Short(i32),
    Long(i32),
    Angle(f32),
    Coord(f32),
    String(Vec<u8>),
    Entity(i32),
}

impl Engine {
    fn g(&self) -> &GlobalVars {
        // SAFETY: the engine's globals live for the whole process; read-only here.
        unsafe { self.globals.as_ref() }
    }
    pub fn time(&self) -> f32 {
        self.g().time
    }
    pub fn max_clients(&self) -> i32 {
        self.g().maxClients
    }
    pub fn max_entities(&self) -> i32 {
        self.g().maxEntities
    }

    /// Validates an edict pointer: non-null, on an `edict_t` boundary inside the engine's entity
    /// array. Computed here rather than with `pfnIndexOfEdict`, which raises `Host_Error` (ends the
    /// map) for a pointer outside the array (`sv_game.c:3365-3373`): a bad pointer is refused instead.
    pub fn edict(&self, p: *const Edict) -> Option<EdictPtr> {
        let ptr = NonNull::new(p as *mut Edict)?;
        let base = self.f.pfnPEntityOfEntIndex?;
        // SAFETY: index 0 (the world) always returns the start of the engine's edict array
        // (`SV_PEntityOfEntIndex`, `sv_game.c:42-60`).
        let world = unsafe { base(0) } as usize;
        let off = (ptr.as_ptr() as usize).checked_sub(world)?;
        let size = core::mem::size_of::<Edict>();
        if world == 0 || off % size != 0 {
            return None;
        }
        let index = i32::try_from(off / size).ok()?;
        (index < self.max_entities()).then_some(EdictPtr { ptr, index })
    }
    pub fn edict_of_index(&self, index: i32) -> Option<EdictPtr> {
        if index < 0 || index >= self.max_entities() {
            return None;
        }
        let f = self.f.pfnPEntityOfEntIndex?;
        // SAFETY: index range-checked above.
        let p = unsafe { f(index) };
        self.edict(p)
    }

    /// `pfnPvAllocEntPrivateData`: the engine-owned block a C game keeps its class in. This
    /// library keeps nothing there, but the engine treats an entity without one as not spawned
    /// (`SV_PEntityOfEntIndex` returns null for it), so every kept entity gets a small block.
    pub fn alloc_private_data(&self, e: EdictPtr) {
        if let Some(f) = self.f.pfnPvAllocEntPrivateData {
            // SAFETY: validated edict; the engine owns and frees the block.
            unsafe { f(e.raw(), 16) };
        }
    }
    pub fn server_print(&self, s: &str) {
        if let Some(f) = self.f.pfnServerPrint {
            let c = cstring(s);
            // SAFETY: valid C string for the duration of the call.
            unsafe { f(c.as_ptr()) }
        }
    }
    fn alert_at(&self, level: c_int, s: &str) {
        if let Some(f) = self.f.pfnAlertMessage {
            let c = cstring(s);
            // SAFETY: fixed "%s" format with one C-string argument.
            unsafe { f(level, c"%s".as_ptr() as *mut c_char, c.as_ptr()) }
        }
    }
    pub fn console(&self, s: &str) {
        self.alert_at(AT_CONSOLE, s)
    }
    pub fn warning(&self, s: &str) {
        self.alert_at(AT_WARNING, s)
    }
    pub fn error(&self, s: &str) {
        self.alert_at(AT_ERROR, s)
    }

    pub fn precache_model(&self, name: &'static CStr) -> i32 {
        // SAFETY: the engine keeps the pointer it is given (GoldSrc behaviour), so only 'static
        // strings are passed: every caller uses a literal.
        self.f.pfnPrecacheModel.map_or(0, |f| unsafe { f(name.as_ptr()) })
    }
    pub fn precache_sound(&self, name: &'static CStr) -> i32 {
        // SAFETY: as for precache_model.
        self.f.pfnPrecacheSound.map_or(0, |f| unsafe { f(name.as_ptr()) })
    }
    pub fn model_index(&self, name: &CStr) -> i32 {
        // SAFETY: valid C string.
        self.f.pfnModelIndex.map_or(0, |f| unsafe { f(name.as_ptr()) })
    }
    pub fn set_model(&self, e: EdictPtr, name: &'static CStr) {
        if let Some(f) = self.f.pfnSetModel {
            // SAFETY: validated edict; the engine stores the model name in its string table.
            unsafe { f(e.raw(), name.as_ptr()) }
        }
    }
    /// `pfnSetModel` with a name from the engine's string pool (map brush models such as `*3`,
    /// which the engine precaches itself). The pool pointer stays valid for the map.
    pub fn set_model_pooled(&self, e: EdictPtr, name: StringT) {
        let (Some(set), Some(sz)) = (self.f.pfnSetModel, self.f.pfnSzFromIndex) else { return };
        if name == 0 {
            return;
        }
        // SAFETY: validated edict; the name pointer is the engine's own pooled string.
        unsafe {
            let p = sz(name);
            if !p.is_null() {
                set(e.raw(), p);
            }
        }
    }
    pub fn set_size(&self, e: EdictPtr, mins: Vec3, maxs: Vec3) {
        if let Some(f) = self.f.pfnSetSize {
            // SAFETY: validated edict, two 3-float arrays.
            unsafe { f(e.raw(), mins.as_ptr(), maxs.as_ptr()) }
        }
    }
    pub fn set_origin(&self, e: EdictPtr, org: Vec3) {
        if let Some(f) = self.f.pfnSetOrigin {
            // SAFETY: validated edict, one 3-float array.
            unsafe { f(e.raw(), org.as_ptr()) }
        }
    }
    pub fn alloc_string(&self, s: &[u8]) -> StringT {
        let c = CString::new(s.iter().copied().take_while(|&b| b != 0).collect::<Vec<u8>>()).unwrap_or_default();
        // SAFETY: the engine copies the string into its own pool.
        self.f.pfnAllocString.map_or(0, |f| unsafe { f(c.as_ptr()) })
    }
    /// The bytes of a `string_t` (empty for 0 or when the engine cannot resolve it).
    pub fn string(&self, s: StringT) -> Vec<u8> {
        if s == 0 {
            return Vec::new();
        }
        // SAFETY: the engine returns a pointer into its string pool; copied out at once.
        self.f.pfnSzFromIndex.map_or(Vec::new(), |f| unsafe { cstr_bytes(f(s)) })
    }
    pub fn light_style(&self, style: i32, pattern: &CStr) {
        if let Some(f) = self.f.pfnLightStyle {
            // SAFETY: valid C string (the engine copies it).
            unsafe { f(style, pattern.as_ptr()) }
        }
    }

    pub fn reg_user_msg(&self, name: &'static CStr, size: i32) -> i32 {
        // SAFETY: the engine keeps the name pointer; 'static by the signature.
        self.f.pfnRegUserMsg.map_or(0, |f| unsafe { f(name.as_ptr(), size) })
    }
    /// One complete user message: `pfnMessageBegin`, the writes, `pfnMessageEnd`.
    pub fn message(&self, dest: i32, id: i32, to: Option<EdictPtr>, args: &[Arg]) {
        let (Some(begin), Some(end)) = (self.f.pfnMessageBegin, self.f.pfnMessageEnd) else { return };
        if id <= 0 {
            return;
        }
        // SAFETY: a null origin is allowed; the edict is validated.
        unsafe { begin(dest, id, core::ptr::null(), to.map_or(core::ptr::null_mut(), |e| e.raw())) };
        for a in args {
            // SAFETY: plain value arguments; strings are valid C strings for the call.
            unsafe {
                match a {
                    Arg::Byte(v) => self.f.pfnWriteByte.map(|f| f(*v)),
                    Arg::Char(v) => self.f.pfnWriteChar.map(|f| f(*v)),
                    Arg::Short(v) => self.f.pfnWriteShort.map(|f| f(*v)),
                    Arg::Long(v) => self.f.pfnWriteLong.map(|f| f(*v)),
                    Arg::Angle(v) => self.f.pfnWriteAngle.map(|f| f(*v)),
                    Arg::Coord(v) => self.f.pfnWriteCoord.map(|f| f(*v)),
                    Arg::Entity(v) => self.f.pfnWriteEntity.map(|f| f(*v)),
                    Arg::String(s) => {
                        let c = CString::new(s.iter().copied().take_while(|&b| b != 0).collect::<Vec<u8>>()).unwrap_or_default();
                        self.f.pfnWriteString.map(|f| f(c.as_ptr()))
                    }
                };
            }
        }
        // SAFETY: closes the message begun above.
        unsafe { end() };
    }

    /// Registers a cvar. The engine keeps the pointer and updates `string` and `value` in place,
    /// so the struct is leaked: it must live as long as the process.
    pub fn register_cvar(&self, name: &'static CStr, default: &'static CStr, flags: u32) -> CvarRef {
        let value = default.to_str().ok().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        let cv: &'static mut Cvar = Box::leak(Box::new(Cvar {
            name: name.as_ptr(),
            string: default.as_ptr(),
            flags,
            value,
            next: core::ptr::null_mut(),
        }));
        let p = NonNull::from(cv);
        if let Some(f) = self.f.pfnCVarRegister {
            // SAFETY: a leaked, valid cvar_t; the engine links it into its list.
            unsafe { f(p.as_ptr()) }
        }
        CvarRef(p)
    }
    pub fn cvar_get_float(&self, name: &CStr) -> f32 {
        // SAFETY: valid C string; an unknown cvar reads as 0.
        self.f.pfnCVarGetFloat.map_or(0.0, |f| unsafe { f(name.as_ptr()) })
    }
    pub fn cvar_set_float(&self, name: &CStr, v: f32) {
        if let Some(f) = self.f.pfnCVarSetFloat {
            // SAFETY: valid C string.
            unsafe { f(name.as_ptr(), v) }
        }
    }
    pub fn cvar_set_string(&self, name: &CStr, v: &str) {
        if let Some(f) = self.f.pfnCVarSetString {
            let c = cstring(v);
            // SAFETY: valid C strings.
            unsafe { f(name.as_ptr(), c.as_ptr()) }
        }
    }

    pub fn cmd_argc(&self) -> i32 {
        // SAFETY: no arguments.
        self.f.pfnCmd_Argc.map_or(0, |f| unsafe { f() })
    }
    pub fn cmd_argv(&self, i: i32) -> String {
        // SAFETY: the engine returns its own argument buffer (or ""); copied out at once.
        self.f.pfnCmd_Argv.map_or(String::new(), |f| unsafe { cstr_string(f(i)) })
    }

    pub fn client_print(&self, e: EdictPtr, s: &str) {
        if let Some(f) = self.f.pfnClientPrintf {
            let c = cstring(s);
            // SAFETY: validated edict; print_console (0); not a format string.
            unsafe { f(e.raw(), 0, c.as_ptr()) }
        }
    }
    pub fn set_client_maxspeed(&self, e: EdictPtr, v: f32) {
        if let Some(f) = self.f.pfnSetClientMaxspeed {
            // SAFETY: validated edict.
            unsafe { f(e.raw(), v) }
        }
    }
    /// The client's userinfo value for `key` (copied).
    pub fn info_value(&self, e: EdictPtr, key: &CStr) -> Vec<u8> {
        let (Some(buf), Some(val)) = (self.f.pfnGetInfoKeyBuffer, self.f.pfnInfoKeyValue) else { return Vec::new() };
        // SAFETY: the engine returns its own info buffer for a valid edict; the value pointer is
        // copied out at once.
        unsafe {
            let b = buf(e.raw());
            if b.is_null() {
                return Vec::new();
            }
            cstr_bytes(val(b, key.as_ptr()))
        }
    }
    pub fn set_client_key_value(&self, e: EdictPtr, key: &CStr, value: &CStr) {
        let (Some(buf), Some(set)) = (self.f.pfnGetInfoKeyBuffer, self.f.pfnSetClientKeyValue) else { return };
        // SAFETY: the engine copies key and value into the client's info buffer; it takes
        // non-const pointers but does not write through them.
        unsafe {
            let b = buf(e.raw());
            if !b.is_null() {
                set(e.index(), b, key.as_ptr() as *mut c_char, value.as_ptr() as *mut c_char);
            }
        }
    }
    /// `pfnGetPhysicsInfoString`, copied into a NUL-terminated buffer of the clientdata size.
    pub fn physinfo(&self, e: EdictPtr, out: &mut [c_char]) {
        let Some(f) = self.f.pfnGetPhysicsInfoString else { return };
        // SAFETY: the engine returns the client's physinfo string; copied out at once.
        let s = unsafe { cstr_bytes(f(e.raw())) };
        let n = s.len().min(out.len().saturating_sub(1));
        for (d, b) in out.iter_mut().zip(s.iter().take(n)) {
            *d = *b as c_char;
        }
        if let Some(last) = out.get_mut(n) {
            *last = 0;
        }
    }
    pub fn set_fat_pvs(&self, org: Vec3) -> VisSet {
        // SAFETY: one 3-float array; the engine returns its own static buffer (or null).
        VisSet(self.f.pfnSetFatPVS.map_or(core::ptr::null_mut(), |f| unsafe { f(org.as_ptr()) }))
    }
    pub fn set_fat_pas(&self, org: Vec3) -> VisSet {
        // SAFETY: as for set_fat_pvs.
        VisSet(self.f.pfnSetFatPAS.map_or(core::ptr::null_mut(), |f| unsafe { f(org.as_ptr()) }))
    }
    /// `pfnCheckVisibility`; a null set means "everything visible" (as the engine treats it).
    pub fn check_visibility(&self, e: EdictPtr, set: VisSet) -> bool {
        if set.0.is_null() {
            return true;
        }
        // SAFETY: validated edict and a set the engine produced (`VisSet` has no safe constructor
        // from an arbitrary pointer).
        self.f.pfnCheckVisibility.is_none_or(|f| unsafe { f(e.raw(), set.0) != 0 })
    }
}

/// A cvar the library registered. The engine updates its value in place.
#[derive(Clone, Copy, Debug)]
pub struct CvarRef(NonNull<Cvar>);

// SAFETY: see `Engine`: single-threaded engine; the cvar is leaked and lives forever.
unsafe impl Send for CvarRef {}
unsafe impl Sync for CvarRef {}

impl CvarRef {
    pub fn value(&self) -> f32 {
        // SAFETY: a leaked cvar_t that only the engine thread writes.
        unsafe { (*self.0.as_ptr()).value }
    }
}
