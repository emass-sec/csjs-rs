// SPDX-License-Identifier: GPL-3.0-or-later
//! The game's `IFileSystem` (S4 6e): ReGameDLL opens `<cwd>/filesystem_stdio.so` from `GiveFnptrsToDll`
//! (`FileSystem_Init`, `public/FileSystem.cpp:34-55`; `Sys_LoadModule` builds the path from the working directory) and
//! keeps the object its `CreateInterface` gives. `csrs-fs-stdio` is that library for this engine; its only working
//! method, `FileExists`, calls back here, and the answer comes from the engine's resources (Xash's `FileExists` fixes
//! the slashes and searches every search path, `engine/filesystem/VFileSystem009.cpp:171-175`).
//!
//! [`Prepared`] puts a copy of the library named `filesystem_stdio.so` in a private temporary folder, opens it first
//! (so the game's `dlopen` of the same path gets the same, already initialised copy) and installs the callback; the
//! game is then given the engine table with that folder as the working directory, which is restored at once. The
//! folder is removed after the call: the mapping stays, and the library is never closed (the game never closes it
//! while running either).

use core::ffi::{c_char, c_int, c_void, CStr};
use std::ffi::CString;
use std::path::{Path, PathBuf};

use crate::active;
use crate::report;

/// The callback `csrs-fs-stdio` calls for `IFileSystem::FileExists`: whether the game path names a file. Asked from
/// inside a game call (a hostage's spawn, the bots' chatter); outside one, no engine is lent and the answer is false,
/// with a note.
pub(crate) unsafe extern "C" fn file_exists(path: *const c_char) -> c_int {
    crate::engfuncs::guard("fs.FileExists", 0, || {
        if path.is_null() {
            return 0;
        }
        // SAFETY: the game's C string.
        let name = unsafe { CStr::from_ptr(path) }.to_string_lossy().into_owned();
        let r = match active::try_cx(|cx| cx.file_size(&name).is_some()) {
            Some(r) => r,
            None => {
                report::note(format!("fs.FileExists(\"{name}\") outside any engine call: answered false"));
                false
            }
        };
        report::fs_file_exists(r);
        if report::logging() {
            report::note(format!("fs.FileExists(\"{name}\") = {r}"));
        }
        c_int::from(r)
    })
}

/// The library copied, opened and given the callback; its folder kept until dropped.
pub(crate) struct Prepared {
    dir: PathBuf,
}

const RTLD_NOW: c_int = 2;

extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

type Install = unsafe extern "C" fn(Option<unsafe extern "C" fn(*const c_char) -> c_int>);

impl Prepared {
    pub(crate) fn new(library: &Path) -> Result<Prepared, String> {
        let dir = std::env::temp_dir().join(format!("csrs-fs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("temporary folder: {e}"))?;
        let p = Prepared { dir };
        let copy = p.dir.join("filesystem_stdio.so");
        std::fs::copy(library, &copy).map_err(|e| format!("copy of {}: {e}", library.display()))?;
        let c = CString::new(copy.as_os_str().as_encoded_bytes()).map_err(|_| "path contains a NUL".to_owned())?;
        // SAFETY: a valid C string; the library's initialisers are Rust's own (no constructors of its own).
        let handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            // SAFETY: dlerror returns a C string or null.
            let msg = unsafe { dlerror() };
            return Err(if msg.is_null() { "dlopen failed".into() } else { unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned() });
        }
        // SAFETY: a handle from dlopen, a C string.
        let install = unsafe { dlsym(handle, c"csrs_fs_install".as_ptr()) };
        // SAFETY: as above.
        if install.is_null() || unsafe { dlsym(handle, c"CreateInterface".as_ptr()) }.is_null() {
            return Err("not a csrs-fs-stdio library (no csrs_fs_install or CreateInterface)".into());
        }
        // SAFETY: `csrs_fs_install`'s signature (`csrs-fs-stdio`); the callback lives for the process.
        unsafe { core::mem::transmute::<*mut c_void, Install>(install)(Some(file_exists)) };
        Ok(p)
    }

    /// `f` with this folder as the working directory, restored afterwards.
    pub(crate) fn with_cwd<R>(&self, f: impl FnOnce() -> R) -> Result<R, String> {
        let before = std::env::current_dir().map_err(|e| format!("working directory: {e}"))?;
        std::env::set_current_dir(&self.dir).map_err(|e| format!("working directory: {e}"))?;
        let r = f();
        std::env::set_current_dir(&before).map_err(|e| format!("working directory back to {}: {e}", before.display()))?;
        Ok(r)
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The callback outside any engine call (no engine lent): false, with a note; a null path is false too.
    #[test]
    fn file_exists_without_an_engine_is_false() {
        let _ = report::take();
        // SAFETY: a null pointer and a C string, as the library passes them.
        assert_eq!(unsafe { file_exists(core::ptr::null()) }, 0);
        // SAFETY: as above.
        assert_eq!(unsafe { file_exists(c"models/hostageA.mdl".as_ptr()) }, 0);
        let r = report::snapshot();
        assert!(r.notes.iter().any(|n| n.contains("outside any engine call")), "{:?}", r.notes);
        assert_eq!(r.fs_file_exists, (1, 0));
        assert!(r.panics.is_empty());
    }
}
