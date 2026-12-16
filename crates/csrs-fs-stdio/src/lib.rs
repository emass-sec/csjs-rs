// SPDX-License-Identifier: GPL-3.0-or-later
//! `filesystem_stdio.so` for a game library hosted by the Rust engine (S4 task 6e: hostage maps).
//!
//! ReGameDLL opens `<cwd>/filesystem_stdio.so` when the engine gives it its function table (`FileSystem_Init`, called
//! from `GiveFnptrsToDll`; `public/FileSystem.cpp:34-55`, `public/interface.cpp`'s `Sys_LoadModule`), asks its
//! `CreateInterface` for `VFileSystem009`, and keeps the object as `g_pFileSystem`. It calls one method of it,
//! `FileExists`: for the hostage models and voices (`dlls/hostage/hostage.cpp:299`, `:1586`) and the bots' chatter
//! (`dlls/bot/cs_bot_chatter.cpp:630`). Without the library the pointer stays null and the first hostage's spawn
//! dereferences it. The C server ships Xash's own (`engine/filesystem/VFileSystem009.cpp`).
//!
//! This library is that object for the Rust engine: `CreateInterface` answers C's way (`VFileSystem009.cpp:506-532`),
//! `FileExists` asks the host through the callback it installed ([`csrs_fs_install`]; the game adapter installs one
//! that asks the engine's resources, as Xash's `FS_FileExists` searches every search path with the slashes fixed), and
//! every other method stops the process with its name, as the adapter's unsupported engine functions do: none is called
//! by this game, and an answer made up for one would be read as real.
//!
//! The object's layout is the Itanium C++ ABI's for `class IFileSystem : public IBaseInterface` (ReGameDLL
//! `public/FileSystem.h:86-202`, `public/interface.h:34-38`): a pointer to the virtual table, whose entries are the two
//! destructors of `IBaseInterface`'s virtual destructor (complete, deleting) and then the 53 methods in declaration
//! order. On i386 a method is a `cdecl` function with `this` first; `bool` comes back in `al`.

use core::ffi::{c_char, c_int, c_void, CStr};
use std::sync::atomic::{AtomicPtr, Ordering};

/// `FILESYSTEM_INTERFACE_VERSION` (`public/FileSystem.h:207`).
pub const INTERFACE_VERSION: &CStr = c"VFileSystem009";

/// The virtual table's entries, in order (0 and 1: the destructors).
pub const METHODS: [&str; 55] = [
    "~IBaseInterface", "~IBaseInterface (deleting)", "Mount", "Unmount", "RemoveAllSearchPaths", "AddSearchPath",
    "RemoveSearchPath", "RemoveFile", "CreateDirHierarchy", "FileExists", "IsDirectory", "Open", "Close", "Seek", "Tell",
    "Size(FileHandle_t)", "Size(const char *)", "GetFileTime", "FileTimeToString", "IsOk", "Flush", "EndOfFile", "Read",
    "Write", "ReadLine", "FPrintf", "GetReadBuffer", "ReleaseReadBuffer", "FindFirst", "FindNext", "FindIsDirectory",
    "FindClose", "GetLocalCopy", "GetLocalPath", "ParseFile", "FullPathToRelativePath", "GetCurrentDirectory",
    "PrintOpenedFiles", "SetWarningFunc", "SetWarningLevel", "LogLevelLoadStarted", "LogLevelLoadFinished",
    "HintResourceNeed", "PauseResourcePreloading", "ResumeResourcePreloading", "SetVBuf", "GetInterfaceVersion",
    "IsFileImmediatelyAvailable", "WaitForResources", "GetWaitForResourcesProgress", "CancelWaitForResources",
    "IsAppReadyForOfflinePlay", "AddPackFile", "OpenFromCacheForRead", "AddSearchPathNoWrite",
];
#[cfg(test)]
const FILE_EXISTS: usize = 9;

/// What the host answers `FileExists` with: non-zero when the game path names a file.
pub type FileExistsFn = unsafe extern "C" fn(path: *const c_char) -> c_int;

/// The installed callback (null: none), kept as a pointer so its provenance survives (Miri's strict provenance).
static CALLBACK: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// The host's answer for `FileExists`. Installed by the adapter after it opens this library and before the game does
/// (both open the same file, so they share this library's one copy).
///
/// # Safety
/// The library keeps `f` and calls it whenever the game asks `FileExists`, from whatever thread the game calls on, until
/// another call replaces it: `f` must stay valid for the life of the process (or until replaced), be safe to call on
/// those threads, and accept a C string or null (S4-R A5, review section 9: the entry stores a caller's function pointer).
#[no_mangle]
pub unsafe extern "C" fn csrs_fs_install(f: Option<FileExistsFn>) {
    CALLBACK.store(f.map_or(core::ptr::null_mut(), |f| f as *mut ()), Ordering::SeqCst);
}

/// The object: its first word points at the table's first entry.
#[repr(C)]
pub struct Object {
    vptr: *const Entry,
}
// SAFETY: immutable, and the table it points at is a static.
unsafe impl Sync for Object {}

type Entry = unsafe extern "C" fn(this: *mut c_void) -> usize;

#[repr(C)]
struct Table([Entry; 55]);

static OBJECT: Object = Object { vptr: TABLE.0.as_ptr() };

fn stop(index: usize) -> ! {
    eprintln!("filesystem_stdio: IFileSystem::{} (entry {index}) is not supported; stopping", METHODS[index]);
    std::process::abort()
}

/// `IFileSystem::FileExists(const char *)`: the host's answer; false with no host (and a line saying so).
unsafe extern "C" fn file_exists(_this: *mut c_void, path: *const c_char) -> bool {
    let f = CALLBACK.load(Ordering::SeqCst);
    if f.is_null() {
        eprintln!("filesystem_stdio: FileExists with no host installed: answered false");
        return false;
    }
    // SAFETY: a `FileExistsFn` stored by `csrs_fs_install`; `path` is the game's C string (or null), passed on.
    unsafe { core::mem::transmute::<*mut (), FileExistsFn>(f)(path) != 0 }
}

/// The destructors: the object is static, and the game never deletes it.
unsafe extern "C" fn destructor(_this: *mut c_void) -> usize {
    0
}

macro_rules! stubs {
    ($($n:literal => $f:ident),* $(,)?) => {
        $(unsafe extern "C" fn $f(_this: *mut c_void) -> usize { stop($n) })*
    };
}
stubs!(2 => s2, 3 => s3, 4 => s4, 5 => s5, 6 => s6, 7 => s7, 8 => s8, 10 => s10, 11 => s11, 12 => s12, 13 => s13,
    14 => s14, 15 => s15, 16 => s16, 17 => s17, 18 => s18, 19 => s19, 20 => s20, 21 => s21, 22 => s22, 23 => s23,
    24 => s24, 25 => s25, 26 => s26, 27 => s27, 28 => s28, 29 => s29, 30 => s30, 31 => s31, 32 => s32, 33 => s33,
    34 => s34, 35 => s35, 36 => s36, 37 => s37, 38 => s38, 39 => s39, 40 => s40, 41 => s41, 42 => s42, 43 => s43,
    44 => s44, 45 => s45, 46 => s46, 47 => s47, 48 => s48, 49 => s49, 50 => s50, 51 => s51, 52 => s52, 53 => s53,
    54 => s54);

static TABLE: Table = Table([
    destructor, destructor, s2, s3, s4, s5, s6, s7, s8,
    // SAFETY (of the cast): entry 9 is called as `bool (*)(IFileSystem *, const char *)`, `file_exists`'s own type;
    // the table only stores it under the common entry type.
    // SAFETY: function pointers of the same size; called only through the real signature by the game.
    unsafe { core::mem::transmute::<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, Entry>(file_exists) },
    s10, s11, s12, s13, s14, s15, s16, s17, s18, s19, s20, s21, s22, s23, s24, s25, s26, s27, s28, s29, s30, s31, s32,
    s33, s34, s35, s36, s37, s38, s39, s40, s41, s42, s43, s44, s45, s46, s47, s48, s49, s50, s51, s52, s53, s54,
]);

/// `CreateInterface` (`VFileSystem009.cpp:506-532`): the object for `VFileSystem009` with `*retval` 0
/// (`IFACE_OK`), else null with `*retval` 1 (`IFACE_FAILED`). Xash also answers its own `fs_api_t` tag, which only
/// its engine asks for.
///
/// # Safety
/// `name` is a C string or null; `retval` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn CreateInterface(name: *const c_char, retval: *mut c_int) -> *mut c_void {
    // SAFETY: the caller's C string.
    let ok = !name.is_null() && unsafe { CStr::from_ptr(name) } == INTERFACE_VERSION;
    if !retval.is_null() {
        // SAFETY: the caller's `int`.
        unsafe { *retval = c_int::from(!ok) };
    }
    if ok {
        core::ptr::addr_of!(OBJECT) as *mut c_void
    } else {
        core::ptr::null_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn exists(path: *const c_char) -> c_int {
        // SAFETY: the test's C string.
        c_int::from(unsafe { CStr::from_ptr(path) }.to_bytes() == b"models/hostage.mdl")
    }

    /// The object as the game's C++ uses it: the table through the first word, `FileExists` at entry 9.
    #[test]
    fn the_interface_answers_file_exists_through_the_host() {
        let mut ret = -1;
        // SAFETY: C strings and an `int`.
        assert!(unsafe { CreateInterface(c"VFileSystem008".as_ptr(), &mut ret) }.is_null());
        assert_eq!(ret, 1);
        // SAFETY: as above.
        let obj = unsafe { CreateInterface(INTERFACE_VERSION.as_ptr(), &mut ret) };
        assert_eq!(ret, 0);
        assert!(!obj.is_null());
        // SAFETY: the object's first word is the table pointer; entry 9 has `file_exists`'s signature.
        let call = |path: &CStr| unsafe {
            let table = *(obj as *const *const Entry);
            let f = core::mem::transmute::<Entry, unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>(*table.add(FILE_EXISTS));
            f(obj, path.as_ptr())
        };
        // SAFETY: no callback, then `exists`, a function that lives for the process and takes any C string.
        unsafe { csrs_fs_install(None) };
        assert!(!call(c"models/hostage.mdl"), "no host: false");
        // SAFETY: as above.
        unsafe { csrs_fs_install(Some(exists)) };
        assert!(call(c"models/hostage.mdl"));
        assert!(!call(c"models/missing.mdl"));
        assert_eq!(METHODS[FILE_EXISTS], "FileExists");
        assert_eq!(METHODS.len(), TABLE.0.len());
    }
}
