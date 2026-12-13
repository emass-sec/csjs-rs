// SPDX-License-Identifier: GPL-3.0-or-later
//! The game library: [`GameLibrary`] is what the adapter needs from it, and [`SharedObject`] is the real one, a
//! shared object opened with `dlopen` in the i686 process. A test fills the same seam with C-shaped Rust functions
//! (the stand-in Miri can check, `tests/boundary.rs`).
//!
//! The C engine's order (`SV_LoadProgs`, `sv_game.c:5232-5310`): `GiveFnptrsToDll`, then `GetNewDLLFunctions`, then
//! `GetEntityAPI2` (or the legacy `GetEntityAPI`); class names are looked up with `dlsym` on the same handle
//! (`SV_GetEntityClass`, `sv_game.c:1064-1068`). ReGameDLL exports no `Server_GetPhysicsInterface`, so the physics
//! interface stays empty (checked in its source, S4 task 6b).

use core::ffi::{c_char, c_int, CStr};

use csrs_abi::tables::{DllFunctions, EngineFuncs, NewDllFunctions};
use csrs_abi::types::{EntVars, GlobalVars};

/// `INTERFACE_VERSION` (`engine/eiface.h`).
pub const INTERFACE_VERSION: c_int = 140;
/// `NEW_DLL_FUNCTIONS_VERSION`.
pub const NEW_DLL_FUNCTIONS_VERSION: c_int = 1;

/// A class function (`LINK_ENTITY_TO_CLASS`): called with the record's `entvars_t *`.
pub type ClassFn = unsafe extern "C" fn(*mut EntVars);

/// What the adapter needs from a game library.
///
/// # Safety
/// An `unsafe trait` (review H1): the adapter relies on what an implementation says. [`GameLibrary::readable_spans`]
/// must name only memory that stays readable for as long as the library may run, and
/// [`GameLibrary::process_global`] must be `true` for any library whose state outlives a [`crate::CGame`] (a
/// shared object: its globals keep the engine's pointers until the process ends).
pub unsafe trait GameLibrary {
    /// `GiveFnptrsToDll(engfuncs, globals)`.
    ///
    /// # Safety
    /// Both pointers must stay valid for as long as the library may run.
    unsafe fn give_fnptrs(&self, eng: *mut EngineFuncs, globals: *mut GlobalVars) -> bool;
    /// `GetNewDLLFunctions`; `false` when the library has none (the table stays empty, as C allows).
    ///
    /// # Safety
    /// `table` must be writable.
    unsafe fn new_dll_functions(&self, table: *mut NewDllFunctions) -> bool;
    /// `GetEntityAPI2`, else `GetEntityAPI`; `false` when neither fills the table.
    ///
    /// # Safety
    /// `table` must be writable.
    unsafe fn entity_api(&self, table: *mut DllFunctions) -> bool;
    /// The class function for a class name, or `None` (`SV_GetEntityClass`).
    fn class(&self, name: &CStr) -> Option<ClassFn>;
    /// Memory to declare readable for strings the game makes from its own data (`MAKE_STRING` of a literal).
    fn readable_spans(&self) -> Vec<(*const u8, usize)>;
    /// For messages.
    fn describe(&self) -> String;
    /// Whether the library's state lives as long as the process (rule 7, section 20.4): then everything it was given
    /// a pointer to is never freed, and it is hosted once per process. `false` only for a stand-in that no code can
    /// reach once its `CGame` is gone (a test library written in Rust).
    fn process_global(&self) -> bool {
        false
    }
    /// `Server_GetBlendingInterface` (`mod_studio.c:1250-1265`), when the library exports it: the game's bone setup
    /// for hitbox traces. `None` for a library without one (the engine then refuses hitbox traces).
    fn blending_interface(&self) -> Option<crate::blend::GetBlending> {
        None
    }
}

/// Why a library could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// Shared objects are opened only in the i686 Linux process.
    WrongTarget,
    /// `dlopen` failed (its message).
    Open(String),
    /// A required export is missing.
    Missing(&'static str),
    /// A game library was already opened in this process (rule 6: one hosting per process, ever; review C1, C3).
    AlreadyHosted,
}

impl core::fmt::Display for OpenError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            OpenError::WrongTarget => write!(f, "the C game library is hosted only by the i686 Linux build"),
            OpenError::AlreadyHosted => write!(f, "a game library was already hosted in this process (one hosting per process)"),
            OpenError::Open(m) => write!(f, "dlopen: {m}"),
            OpenError::Missing(s) => write!(f, "the library has no {s} export"),
        }
    }
}

impl std::error::Error for OpenError {}

pub use imp::SharedObject;

#[cfg(all(target_os = "linux", target_arch = "x86"))]
mod imp {
    use core::ffi::{c_char, c_int, c_void, CStr};
    use std::ffi::CString;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// Rule 6: claimed by the first [`SharedObject::open`] in the process, on any thread, and never released, not
    /// even when its `CGame` is dropped or its load fails (review C1, C3). The library's globals (engine table,
    /// `gpGlobals`, `cvar_t` redirections) are one copy per process.
    static HOSTED: AtomicBool = AtomicBool::new(false);

    const RTLD_NOW: c_int = 2;
    const PT_LOAD: u32 = 1;
    const PF_R: u32 = 4;

    #[repr(C)]
    struct DlInfo {
        dli_fname: *const c_char,
        dli_fbase: *mut c_void,
        dli_sname: *const c_char,
        dli_saddr: *mut c_void,
    }

    /// `struct dl_phdr_info` (its first four fields; the callback gets the size).
    #[repr(C)]
    struct DlPhdrInfo {
        dlpi_addr: u32,
        dlpi_name: *const c_char,
        dlpi_phdr: *const Elf32Phdr,
        dlpi_phnum: u16,
    }

    #[repr(C)]
    struct Elf32Phdr {
        p_type: u32,
        p_offset: u32,
        p_vaddr: u32,
        p_paddr: u32,
        p_filesz: u32,
        p_memsz: u32,
        p_flags: u32,
        p_align: u32,
    }

    extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
        fn dladdr(addr: *const c_void, info: *mut DlInfo) -> c_int;
        fn dl_iterate_phdr(cb: unsafe extern "C" fn(*mut DlPhdrInfo, usize, *mut c_void) -> c_int, data: *mut c_void) -> c_int;
    }

    /// A shared object opened with `dlopen`. Never closed: the game keeps pointers to engine memory and the engine
    /// keeps pointers to the game's functions for the life of the process (as the C engine does until shutdown).
    pub struct SharedObject {
        handle: *mut c_void,
        name: String,
    }

    type GiveFnptrs = unsafe extern "C" fn(*mut EngineFuncs, *mut GlobalVars);
    type GetApi2 = unsafe extern "C" fn(*mut DllFunctions, *mut c_int) -> c_int;
    type GetApi = unsafe extern "C" fn(*mut DllFunctions, c_int) -> c_int;
    type GetNew = unsafe extern "C" fn(*mut NewDllFunctions, *mut c_int) -> c_int;

    impl SharedObject {
        /// Opens the library at `path` (resolving every symbol now, `RTLD_NOW`). Only once per process: a second call
        /// fails with [`OpenError::AlreadyHosted`], whatever happened to the first.
        pub fn open(path: &std::path::Path) -> Result<SharedObject, OpenError> {
            let c = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| OpenError::Open("path contains a NUL".into()))?;
            if HOSTED.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                return Err(OpenError::AlreadyHosted);
            }
            // SAFETY: a valid C string; dlopen runs the library's initialisers, which is what loading it means.
            let handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
            if handle.is_null() {
                // SAFETY: dlerror returns a C string or null.
                let msg = unsafe { dlerror() };
                let msg = if msg.is_null() { "unknown error".to_owned() } else { unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned() };
                return Err(OpenError::Open(msg));
            }
            let name = path.file_name().map_or_else(|| "game library".into(), |n| n.to_string_lossy().into_owned());
            let so = SharedObject { handle, name };
            if so.sym(c"GiveFnptrsToDll").is_null() {
                return Err(OpenError::Missing("GiveFnptrsToDll"));
            }
            if so.sym(c"GetEntityAPI2").is_null() && so.sym(c"GetEntityAPI").is_null() {
                return Err(OpenError::Missing("GetEntityAPI2 or GetEntityAPI"));
            }
            Ok(so)
        }

        fn sym(&self, name: &CStr) -> *mut c_void {
            // SAFETY: a handle from dlopen and a C string.
            unsafe { dlsym(self.handle, name.as_ptr()) }
        }
    }

    struct Find {
        inside: usize,
        spans: Vec<(*const u8, usize)>,
    }

    unsafe extern "C" fn each_object(info: *mut DlPhdrInfo, _size: usize, data: *mut c_void) -> c_int {
        // SAFETY: the loader passes a valid `dl_phdr_info` and our `Find`.
        let (info, find) = unsafe { (&*info, &mut *(data as *mut Find)) };
        let phdrs = if info.dlpi_phdr.is_null() { &[][..] } else { unsafe { core::slice::from_raw_parts(info.dlpi_phdr, usize::from(info.dlpi_phnum)) } };
        let loads = || phdrs.iter().filter(|p| p.p_type == PT_LOAD);
        let base = info.dlpi_addr as usize;
        let holds = loads().any(|p| (base + p.p_vaddr as usize..base + (p.p_vaddr + p.p_memsz) as usize).contains(&find.inside));
        if !holds {
            return 0;
        }
        for p in loads().filter(|p| p.p_flags & PF_R != 0) {
            // The library's own mapping, as the dynamic loader reports it. C memory has no Rust provenance; the
            // integer-to-pointer cast exposes the address, which is what reading C data through it needs.
            find.spans.push(((base + p.p_vaddr as usize) as *const u8, p.p_memsz as usize));
        }
        1
    }

    // SAFETY: the readable spans are the library's own `PT_LOAD` mappings, which stay mapped because the library is
    // never closed; `process_global` is `true`.
    unsafe impl GameLibrary for SharedObject {
        fn process_global(&self) -> bool {
            true
        }

        unsafe fn give_fnptrs(&self, eng: *mut EngineFuncs, globals: *mut GlobalVars) -> bool {
            let p = self.sym(c"GiveFnptrsToDll");
            if p.is_null() {
                return false;
            }
            // SAFETY: the export's C signature (`engine/eiface.h`); the caller keeps both pointers alive.
            unsafe { core::mem::transmute::<*mut c_void, GiveFnptrs>(p)(eng, globals) };
            true
        }

        unsafe fn new_dll_functions(&self, table: *mut NewDllFunctions) -> bool {
            let p = self.sym(c"GetNewDLLFunctions");
            if p.is_null() {
                return false;
            }
            let mut version = NEW_DLL_FUNCTIONS_VERSION;
            // SAFETY: the export's C signature; `table` is writable.
            unsafe { core::mem::transmute::<*mut c_void, GetNew>(p)(table, &mut version) != 0 }
        }

        unsafe fn entity_api(&self, table: *mut DllFunctions) -> bool {
            let p2 = self.sym(c"GetEntityAPI2");
            if !p2.is_null() {
                let mut version = INTERFACE_VERSION;
                // SAFETY: the export's C signature; `table` is writable.
                if unsafe { core::mem::transmute::<*mut c_void, GetApi2>(p2)(table, &mut version) } != 0 {
                    return true;
                }
            }
            let p = self.sym(c"GetEntityAPI");
            // SAFETY: as above.
            !p.is_null() && unsafe { core::mem::transmute::<*mut c_void, GetApi>(p)(table, INTERFACE_VERSION) } != 0
        }

        fn blending_interface(&self) -> Option<crate::blend::GetBlending> {
            let p = self.sym(c"Server_GetBlendingInterface");
            // SAFETY: the export's C signature (`Server_GetBlendingInterface`, `r_studioint.h`; ReGameDLL
            // `dlls/animation.cpp:527`).
            (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut c_void, crate::blend::GetBlending>(p) })
        }

        fn class(&self, name: &CStr) -> Option<ClassFn> {
            let p = self.sym(name);
            // SAFETY: a class export has this signature (`LINK_ENTITY_TO_CLASS`, `dlls/util.h`). A non-class symbol of
            // the same name would be called wrongly; the C engine has the same exposure.
            (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut c_void, ClassFn>(p) })
        }

        fn readable_spans(&self) -> Vec<(*const u8, usize)> {
            let mut info = DlInfo { dli_fname: core::ptr::null(), dli_fbase: core::ptr::null_mut(), dli_sname: core::ptr::null(), dli_saddr: core::ptr::null_mut() };
            let probe = self.sym(c"GiveFnptrsToDll");
            // SAFETY: a symbol address and a writable `Dl_info`.
            if probe.is_null() || unsafe { dladdr(probe, &mut info) } == 0 {
                return Vec::new();
            }
            let mut find = Find { inside: probe as usize, spans: Vec::new() };
            // SAFETY: the callback matches `dl_iterate_phdr`'s and reads only what the loader passes.
            unsafe { dl_iterate_phdr(each_object, &mut find as *mut Find as *mut c_void) };
            find.spans
        }

        fn describe(&self) -> String {
            self.name.clone()
        }
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86")))]
mod imp {
    use super::*;

    /// Not available on this target: [`SharedObject::open`] always fails with [`OpenError::WrongTarget`].
    pub struct SharedObject(());

    impl SharedObject {
        pub fn open(_path: &std::path::Path) -> Result<SharedObject, OpenError> {
            Err(OpenError::WrongTarget)
        }
    }

    // SAFETY: nothing is readable and nothing runs.
    unsafe impl GameLibrary for SharedObject {
        unsafe fn give_fnptrs(&self, _eng: *mut EngineFuncs, _globals: *mut GlobalVars) -> bool {
            false
        }
        unsafe fn new_dll_functions(&self, _table: *mut NewDllFunctions) -> bool {
            false
        }
        unsafe fn entity_api(&self, _table: *mut DllFunctions) -> bool {
            false
        }
        fn class(&self, _name: &CStr) -> Option<ClassFn> {
            None
        }
        fn readable_spans(&self) -> Vec<(*const u8, usize)> {
            Vec::new()
        }
        fn describe(&self) -> String {
            "no game library on this target".into()
        }
    }
}

/// A C string for a class name or path, from its bytes (lossless); interior NULs cut it, as C would.
pub(crate) fn c_name(s: &[u8]) -> std::ffi::CString {
    let cut = s.split(|&b| b == 0).next().unwrap_or(&[]);
    std::ffi::CString::new(cut).unwrap_or_default()
}

/// Reads a C string from the game, lossily (`None` for null).
///
/// # Safety
/// `p` must be null or point at a NUL-terminated string.
pub(crate) unsafe fn c_str_lossy(p: *const c_char) -> Option<String> {
    // SAFETY: by the caller.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}
