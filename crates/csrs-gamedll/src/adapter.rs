// SPDX-License-Identifier: GPL-3.0-or-later
//! The adapter's state that the trampolines reach: the library, the C structures the engine owns for the game
//! (`globalvars_t`, `enginefuncs_t`, `playermove_t`, the `cvar_t`s), the user message being built, the info
//! buffers. One per thread (rule 6), installed when [`crate::CGame`] is made and removed when it is dropped; under a
//! real library it is then leaked, not freed, because the library keeps pointers into it (rule 7).
//!
//! **Borrow rule.** [`with`] lends the state for a closure; the closure never calls into C and never calls an engine
//! service, because both can come back into a trampoline that needs the state again. Trampolines copy out what they
//! need, release it, then call.
//!
//! Everything C keeps a pointer to is a raw allocation published from its base (rule 1): [`CBox`] for structs,
//! [`CText`] for strings, [`InfoBuf`] for the info buffers. Rust reads and writes them through the same raw
//! pointer, for the length of one statement, while C does not run.

use core::ffi::{c_char, c_int, CStr};
use core::ptr::NonNull;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::rc::Rc;

use csrs_abi::pm::PlayerMove;
use csrs_abi::tables::EngineFuncs;
use csrs_abi::types::{Cvar, Edict, GlobalVars};
use csrs_game::{MsgArg, Vec3};

use crate::heap::CHeap;
use crate::library::{c_name, ClassFn, GameLibrary};

/// How the adapter answers questions the C engine answers from its command line and build.
#[derive(Clone, Debug)]
pub struct Config {
    /// `GetGameDir`.
    pub game_dir: String,
    /// `IsDedicatedServer`.
    pub dedicated: bool,
    /// The parameters after the program name that `CheckParm` searches (`-port`, `27015`, …).
    pub command_line: Vec<String>,
    /// Keep the call log ([`crate::report`]).
    pub call_log: bool,
    /// Print the call log to stderr as it happens.
    pub trace: bool,
    /// What an engine function the adapter does not implement does (review M1).
    pub on_unsupported: OnUnsupported,
    /// Diagnostics (task 6c): run the Rust movement port (`csrs_pmove`) on a copy of every `PM_Move`, on the same
    /// world with a copy of the generator, and count where its result differs from the game library's
    /// ([`crate::report::Report::movement_differences`]).
    pub compare_movement: bool,
    /// The `filesystem_stdio.so` the game opens for its `IFileSystem` (`csrs-fs-stdio`, any file name): needed by
    /// hostage maps and bot chatter (S4 6e). `None`: the game finds none, prints so, and keeps a null pointer, which a
    /// hostage's spawn dereferences.
    pub filesystem: Option<std::path::PathBuf>,
    /// Lend a navigation mesh that is not pinned in `refs/upstream/nav-meshes.tsv` (S4-R R6). Off by default: the
    /// bundled loader corrupts memory on a malformed mesh. Only an explicit operator choice sets it.
    pub allow_unpinned_nav: bool,
}

/// What an unsupported engine function does when the game calls it (section 20.2; review M1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnUnsupported {
    /// Write the report line, then abort the process: returning would let C read out-parameters that were never
    /// written, which is undefined behaviour inside the process instead of a clean stop. The default.
    #[default]
    Stop,
    /// Exploration only: count and report the call, zero-fill the out-parameters of the slots that have them (the
    /// traces, `GetAimVector`, `VecToAngles`, `GetBonePosition`, `GetAttachment`, `GetPlayerStats`, `CRC32_Init`),
    /// and return zero.
    Continue,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            game_dir: "cstrike".into(),
            dedicated: true,
            command_line: Vec::new(),
            call_log: false,
            trace: false,
            on_unsupported: OnUnsupported::Stop,
            compare_movement: false,
            filesystem: None,
            allow_unpinned_nav: false,
        }
    }
}

/// `(MAX_MAP_LEAFS + 7) / 8` (`common/bspfile.h:76`: 131072 leafs).
pub(crate) const FAT_BYTES: usize = 131_072usize.div_ceil(8);

/// A zeroed `T` from `alloc_zeroed`, published to C from its raw pointer (rule 1).
pub(crate) struct CBox<T> {
    ptr: NonNull<T>,
}

impl<T> CBox<T> {
    /// Only for C mirrors whose all-zero value is valid (integers, floats, raw and optional function pointers).
    pub(crate) fn zeroed() -> CBox<T> {
        let layout = Layout::new::<T>();
        assert!(layout.size() > 0);
        // SAFETY: a non-zero size.
        let ptr = NonNull::new(unsafe { alloc_zeroed(layout) } as *mut T).expect("allocation");
        CBox { ptr }
    }

    pub(crate) fn as_ptr(&self) -> *mut T {
        self.ptr.as_ptr()
    }
}

impl<T> Drop for CBox<T> {
    fn drop(&mut self) {
        // SAFETY: allocated in `zeroed` with this layout.
        unsafe { dealloc(self.ptr.as_ptr() as *mut u8, Layout::new::<T>()) };
    }
}

/// A NUL-terminated string C may keep a pointer to: from `CString::into_raw`, freed on drop. Text with a NUL inside
/// is cut there, as C would read it.
pub(crate) struct CText(NonNull<c_char>);

impl CText {
    pub(crate) fn new(s: &str) -> CText {
        CText::from_bytes(s.as_bytes())
    }

    pub(crate) fn from_bytes(b: &[u8]) -> CText {
        let cut = b.iter().position(|&c| c == 0).map_or(b, |n| &b[..n]);
        let c = CString::new(cut).unwrap_or_default();
        // SAFETY: `into_raw` never returns null.
        CText(unsafe { NonNull::new_unchecked(c.into_raw()) })
    }

    pub(crate) fn as_ptr(&self) -> *const c_char {
        self.0.as_ptr()
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        // SAFETY: our own NUL-terminated string; C only reads it.
        unsafe { CStr::from_ptr(self.0.as_ptr()) }.to_bytes()
    }
}

impl Default for CText {
    fn default() -> Self {
        CText::new("")
    }
}

impl Drop for CText {
    fn drop(&mut self) {
        // SAFETY: from `CString::into_raw` in `from_bytes`, not freed before.
        drop(unsafe { CString::from_raw(self.0.as_ptr()) });
    }
}

/// A `cvar_t` the game holds a pointer to, kept in step with the engine's value.
pub(crate) struct CvarLink {
    pub name: String,
    /// The game's own struct (`CVarRegister`) or one of ours (`CVarGetPointer`).
    pub ptr: *mut Cvar,
    /// Ours, when we made the struct; kept alive (never read) because the game holds the pointer.
    #[allow(dead_code)]
    pub own: Option<CBox<Cvar>>,
    /// The name an own struct points at; kept alive for the same reason.
    #[allow(dead_code)]
    pub c_name: CText,
    /// What `ptr->string` points at now; replaced (and the old one freed) when the value changes, as in C.
    pub c_string: CText,
}

/// `MessageBegin` … `MessageEnd` in progress.
pub(crate) struct MsgBuild {
    pub dest: c_int,
    pub msg_type: c_int,
    pub origin: Option<Vec3>,
    pub ed: *mut Edict,
    pub args: Vec<MsgArg>,
}

/// `svs.localinfo`, `svs.serverinfo`: fixed buffers the game is given pointers to.
pub(crate) struct InfoBuf {
    ptr: NonNull<c_char>,
    len: usize,
}

impl InfoBuf {
    pub(crate) fn new(len: usize) -> InfoBuf {
        let len = len.max(1);
        let layout = Layout::array::<c_char>(len).expect("layout");
        // SAFETY: a non-zero size.
        let ptr = NonNull::new(unsafe { alloc_zeroed(layout) } as *mut c_char).expect("allocation");
        InfoBuf { ptr, len }
    }

    pub(crate) fn ptr(&self) -> *mut c_char {
        self.ptr.as_ptr()
    }

    /// The info string, up to its NUL.
    pub(crate) fn text(&self) -> String {
        // SAFETY: `len` bytes of our block; C does not run.
        let b = unsafe { core::slice::from_raw_parts(self.ptr.as_ptr() as *const u8, self.len) };
        String::from_utf8_lossy(crate::cmem::until_nul(b)).into_owned()
    }

    /// The whole buffer replaced by `text`, cut to fit with its NUL (the engine's copy of a client's userinfo).
    pub(crate) fn replace(&self, text: &str) {
        let n = text.len().min(self.len - 1);
        // SAFETY: `len` bytes of our block, `n < len`; C does not run.
        unsafe {
            core::ptr::copy_nonoverlapping(text.as_ptr(), self.ptr.as_ptr() as *mut u8, n);
            core::ptr::write_bytes(self.ptr.as_ptr().add(n), 0, self.len - n);
        }
    }

    /// `Info_SetValueForKey` on the buffer.
    pub(crate) fn set(&self, key: &str, value: &str) -> bool {
        // SAFETY: as in `text`; the slice lives only for this call.
        let b = unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) };
        info_set(b, key, value)
    }
}

impl Drop for InfoBuf {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this layout.
        unsafe { dealloc(self.ptr.as_ptr() as *mut u8, Layout::array::<c_char>(self.len).expect("layout")) };
    }
}

/// `MAX_LOCALINFO_STRING` (`engine/server/server.h:61`), `MAX_SERVERINFO_STRING` (`engine/common/common.h:133`).
pub(crate) const LOCALINFO_SIZE: usize = 32768;
pub(crate) const SERVERINFO_SIZE: usize = 512;
/// `MAX_INFO_STRING` (`common/com_model.h:419`): `cl->userinfo`.
pub(crate) const USERINFO_SIZE: usize = 256;
/// `MAX_QPATH` for `sv.name`.
pub(crate) const MAP_NAME_SIZE: usize = 64;

pub(crate) struct Adapter {
    pub lib: Rc<dyn GameLibrary>,
    /// The C-visible memory, shared with the store (rule 7).
    pub heap: Rc<CHeap>,
    /// `NEW_DLL_FUNCTIONS::pfnOnFreeEntPrivateData`, for the two trampolines that free private data.
    pub on_free: Option<unsafe extern "C" fn(*mut csrs_abi::types::Edict)>,
    pub string_base: *const c_char,
    pub globals: CBox<GlobalVars>,
    pub engfuncs: CBox<EngineFuncs>,
    pub pmove: CBox<PlayerMove>,
    /// `svgame.pmove->movevars`: the engine's `movevars_t`, copied in before each `PM_Move`.
    pub pm_movevars: CBox<csrs_abi::pm::MoveVars>,
    /// The movement callbacks' answers C reads (`crate::pmove`).
    pub pm_memory: CBox<crate::pmove::PmMemory>,
    /// `pfnSetFatPVS`/`pfnSetFatPAS`'s static buffers (`sv_game.c:4223-4260`, `(MAX_MAP_LEAFS + 7) / 8` bytes): C
    /// memory the game keeps and passes back to `pfnCheckVisibility` and `AddToFullPack`.
    pub fat_pvs: CBox<[u8; FAT_BYTES]>,
    pub fat_pas: CBox<[u8; FAT_BYTES]>,
    /// What the two buffers hold now, as the engine's sets (PVS, PAS).
    pub fat_sets: [Option<csrs_game::VisSet>; 2],
    /// The pointers `pfnSetupVisibility` answered for the client being packed (PVS, PAS); null for "everything".
    pub view_sets: (*mut u8, *mut u8),
    /// The network events' C structures, zeroed before each call.
    pub net_state: CBox<csrs_abi::types::EntityState>,
    pub net_client: CBox<csrs_abi::types::ClientData>,
    pub net_weapons: CBox<[csrs_abi::types::WeaponData; csrs_game::net::MAX_WEAPONS]>,
    /// `host.player_mins[0]` and `host.player_maxs[0]`, which `pfnCreateBaseline` gets as pointers.
    pub baseline_hull: CBox<[Vec3; 2]>,
    /// `pfnTraceTexture`'s answer: the texture's 16-byte name, then zeros. C answers a pointer into the map's
    /// texture; the game copies it before its next engine call (`util.cpp:1585-1598`, `sound.cpp:1633-1648`,
    /// `player.cpp:6958-6961`), so one buffer, rewritten per call, gives the same text. The zeros keep the game's
    /// `pTextureName += 2` (after a leading `-` or `+`) inside the buffer for any name.
    pub texture_name: CBox<[u8; 20]>,
    /// The game's bone setup and the memory it was given (`crate::blend`).
    pub blend: crate::blend::Blend,
    pub config: Config,
    /// `svs.maxclients`, from the first top-level call.
    pub max_clients: usize,
    /// The command line as C strings, for `CheckParm`'s `ppnext`.
    pub argv: Vec<CText>,
    pub classes: HashMap<Vec<u8>, Option<ClassFn>>,
    pub cvars: Vec<CvarLink>,
    /// The engine's cvar change counter and the number of links when the mirrors were last brought into step
    /// (`game::prepare`): equal readings mean the copy can be skipped.
    pub cvars_synced: Option<(u64, usize)>,
    /// `CVarGetString` results for variables the game holds no struct for: valid until the value changes.
    pub cvar_strings: HashMap<String, CText>,
    pub msg: Option<MsgBuild>,
    pub localinfo: InfoBuf,
    pub serverinfo: InfoBuf,
    /// `cl->userinfo` per client slot, mirrored from the engine at each `userinfo_changed` (made at `init`).
    pub client_info: Vec<InfoBuf>,
    /// The `(char *)""` `GetInfoKeyBuffer` gives for an edict without a buffer.
    pub empty: InfoBuf,
    /// `Info_ValueForKey`'s rotating result buffers.
    pub info_values: [CText; 4],
    pub info_values_next: usize,
    /// `cmd_argv` and `cmd_args` of the command being run (`ClientCommand`), as `Cmd_TokenizeString` left them.
    pub cmd_argv: Vec<CText>,
    pub cmd_args: Option<CText>,
    /// `GetPhysicsInfoString` results, one per client slot.
    pub physinfo_strings: Vec<CText>,
    /// `AddServerCommand`: name and the game's function, for a console the host does not have yet.
    pub commands: Vec<(String, Option<unsafe extern "C" fn()>)>,
    /// `DeltaAddEncoder`: name and the game's encoder.
    pub encoders: Vec<(String, Option<unsafe extern "C" fn()>)>,
    /// `ServerCommand` texts, kept for the report (the engine's command buffer runs them).
    pub server_commands: Vec<String>,
    /// `sv.name`: a fixed block (readable for strings) that `globalvars_t::mapname` is a `MAKE_STRING` of.
    pub map_name: *mut u8,
    /// Names of the files lent to C and not yet returned, by address (for the log of `FreeFile`).
    pub lent: HashMap<usize, String>,
}

thread_local! {
    static ADAPTER: RefCell<Option<Adapter>> = const { RefCell::new(None) };
}

/// Lends the state to `f`; `None` when no adapter is installed. `f` must not call into C or the engine.
pub(crate) fn with<R>(f: impl FnOnce(&mut Adapter) -> R) -> Option<R> {
    ADAPTER.with_borrow_mut(|a| a.as_mut().map(f))
}

pub(crate) fn installed() -> bool {
    ADAPTER.with_borrow(Option::is_some)
}

pub(crate) fn install(a: Adapter) {
    ADAPTER.with_borrow_mut(|slot| {
        assert!(slot.is_none(), "one adapter per thread");
        *slot = Some(a);
    });
    crate::report::clear_poison();
}

pub(crate) fn uninstall() -> Option<Adapter> {
    ADAPTER.with_borrow_mut(Option::take)
}

impl Adapter {
    pub(crate) fn new(lib: Rc<dyn GameLibrary>, heap: Rc<CHeap>, engfuncs: CBox<EngineFuncs>, config: Config) -> Adapter {
        let map_name = heap.mem.alloc_fixed(MAP_NAME_SIZE);
        let argv = config.command_line.iter().map(|s| CText::new(s)).collect();
        let string_base = heap.string_base() as *const c_char;
        Adapter {
            lib,
            heap,
            on_free: None,
            string_base,
            globals: CBox::zeroed(),
            engfuncs,
            pmove: CBox::zeroed(),
            pm_movevars: CBox::zeroed(),
            pm_memory: CBox::zeroed(),
            fat_pvs: CBox::zeroed(),
            fat_pas: CBox::zeroed(),
            fat_sets: [None, None],
            view_sets: (core::ptr::null_mut(), core::ptr::null_mut()),
            net_state: CBox::zeroed(),
            net_client: CBox::zeroed(),
            net_weapons: CBox::zeroed(),
            baseline_hull: CBox::zeroed(),
            texture_name: CBox::zeroed(),
            blend: crate::blend::Blend::new(),
            config,
            max_clients: 0,
            argv,
            classes: HashMap::new(),
            cvars: Vec::new(),
            cvars_synced: None,
            cvar_strings: HashMap::new(),
            msg: None,
            localinfo: InfoBuf::new(LOCALINFO_SIZE),
            serverinfo: InfoBuf::new(SERVERINFO_SIZE),
            client_info: Vec::new(),
            empty: InfoBuf::new(1),
            info_values: Default::default(),
            info_values_next: 0,
            physinfo_strings: Vec::new(),
            cmd_argv: Vec::new(),
            cmd_args: None,
            commands: Vec::new(),
            encoders: Vec::new(),
            server_commands: Vec::new(),
            map_name,
            lent: HashMap::new(),
        }
    }

    /// The class function for a name (its bytes, losslessly), cached (`dlsym` once per name).
    pub(crate) fn class(&mut self, name: &[u8]) -> Option<ClassFn> {
        if let Some(&f) = self.classes.get(name) {
            return f;
        }
        let f = self.lib.class(&c_name(name));
        self.classes.insert(name.to_owned(), f);
        f
    }

    /// `MAKE_STRING` of memory the engine owns: the 32-bit offset of `p` from `pStringBase`.
    pub(crate) fn make_string(&self, p: *const u8) -> c_int {
        (p as usize).wrapping_sub(self.string_base as usize) as c_int
    }

    pub(crate) fn globals(&self) -> *mut GlobalVars {
        self.globals.as_ptr()
    }

    /// The cvar link by name (case-insensitive, as `Cvar_FindVar`).
    pub(crate) fn cvar(&mut self, name: &str) -> Option<&mut CvarLink> {
        self.cvars.iter_mut().find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// Writes `sv.name` (cut to `MAX_QPATH - 1` bytes) and returns its `string_t`.
    pub(crate) fn set_map_name(&mut self, name: &str) -> c_int {
        let b = &name.as_bytes()[..name.len().min(MAP_NAME_SIZE - 1)];
        // SAFETY: our fixed block of `MAP_NAME_SIZE` bytes, from its raw base; C does not run.
        unsafe {
            core::ptr::copy_nonoverlapping(b.as_ptr(), self.map_name, b.len());
            *self.map_name.add(b.len()) = 0;
        }
        self.make_string(self.map_name)
    }
}

/// `Info_SetValueForKey` on a buffer, reduced: a key or value holding `\` or `"` is refused, an empty value removes the
/// key, a pair that does not fit is refused and the buffer left as it was. C (`Info_SetValueForStarKey`, `common/infostring.c`) removes the old pair with `Info_RemoveKey` (the first
/// key that begins with `key`, case counting), refuses `..` and over-long keys or values, and on overflow drops the new
/// pair but answers true. Here every pair whose key equals `key` ignoring case goes, and an overflow changes nothing.
pub(crate) fn info_set(buf: &mut [c_char], key: &str, value: &str) -> bool {
    if key.is_empty() || key.contains(['\\', '"']) || value.contains(['\\', '"']) {
        return false;
    }
    let cur: Vec<u8> = buf.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    let text = String::from_utf8_lossy(&cur).into_owned();
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut it = text.split('\\').skip(1);
    while let (Some(k), Some(v)) = (it.next(), it.next()) {
        if !k.eq_ignore_ascii_case(key) {
            pairs.push((k.to_owned(), v.to_owned()));
        }
    }
    if !value.is_empty() {
        pairs.push((key.to_owned(), value.to_owned()));
    }
    let out: String = pairs.iter().map(|(k, v)| format!("\\{k}\\{v}")).collect();
    if out.len() + 1 > buf.len() {
        return false;
    }
    for (i, b) in out.bytes().chain(core::iter::once(0)).enumerate() {
        buf[i] = b as c_char;
    }
    true
}

/// `Info_ValueForKey` (`common/infostring.c:186-226`) on an info string: the leading backslash optional, keys
/// compared exactly (`Q_strcmp`, case counts), keys and values read at most 127 bytes at a time (a longer one goes on
/// in the next read, as in C), "" when the key is missing or the string ends inside a key.
pub(crate) fn info_get(text: &str, key: &str) -> String {
    const MAX_KV: usize = 128;
    let s = text.as_bytes();
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let mut i = usize::from(at(0) == b'\\');
    loop {
        let start = i;
        while i - start < MAX_KV - 1 && at(i) != b'\\' {
            if at(i) == 0 {
                return String::new();
            }
            i += 1;
        }
        let pkey = &s[start..i];
        i += 1;
        let vstart = i.min(s.len());
        while i - vstart < MAX_KV - 1 && at(i) != 0 && at(i) != b'\\' {
            i += 1;
        }
        if pkey == key.as_bytes() {
            return String::from_utf8_lossy(&s[vstart..i.min(s.len())]).into_owned();
        }
        if at(i) == 0 {
            return String::new();
        }
        i += 1;
    }
}

/// A library with no exports, for unit tests that need an installed adapter.
#[cfg(test)]
pub(crate) struct NoLibrary;

// SAFETY: no readable spans, and nothing of it runs.
#[cfg(test)]
unsafe impl GameLibrary for NoLibrary {
    unsafe fn give_fnptrs(&self, _: *mut EngineFuncs, _: *mut GlobalVars) -> bool {
        false
    }
    unsafe fn new_dll_functions(&self, _: *mut csrs_abi::tables::NewDllFunctions) -> bool {
        false
    }
    unsafe fn entity_api(&self, _: *mut csrs_abi::tables::DllFunctions) -> bool {
        false
    }
    fn class(&self, _: &CStr) -> Option<ClassFn> {
        None
    }
    fn readable_spans(&self) -> Vec<(*const u8, usize)> {
        Vec::new()
    }
    fn describe(&self) -> String {
        "no library".into()
    }
}

/// Installs a bare adapter over `heap` for a unit test; removed when the guard drops.
#[cfg(test)]
pub(crate) fn test_install(heap: Rc<CHeap>, config: Config) -> impl Drop {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            uninstall();
        }
    }
    install(Adapter::new(Rc::new(NoLibrary), heap, CBox::zeroed(), config));
    Guard
}

/// `SV_CopyTraceToGlobal` (`sv_game.c:193-209`): a trace's result in `globals->trace_*`, `trace_flags` cleared ("always
/// reset config flags when trace is finished"), and `trace_ent` the hit edict, or the world for none. `hit` is the
/// edict pointer the caller chose for the result (C passes the hit slot's even if it was freed since; review L6).
pub(crate) fn copy_trace_to_globals(c: &csrs_game::TraceResult, hit: *mut Edict) {
    with(|a| {
        let g = a.globals();
        // SAFETY: the adapter's own globals, written between C calls (C does not run while this runs).
        unsafe {
            (*g).trace_allsolid = f32::from(u8::from(c.all_solid));
            (*g).trace_startsolid = f32::from(u8::from(c.start_solid));
            (*g).trace_fraction = c.fraction;
            (*g).trace_endpos = c.end;
            (*g).trace_plane_normal = c.plane_normal;
            (*g).trace_plane_dist = c.plane_dist;
            (*g).trace_ent = hit;
            (*g).trace_inopen = f32::from(u8::from(c.in_open));
            (*g).trace_inwater = f32::from(u8::from(c.in_water));
            (*g).trace_hitgroup = c.hitgroup;
            (*g).trace_flags = 0;
        }
    });
}

/// `globals->trace_flags = 0`, as `SV_ConvertTrace` ends ("always reset config flags when trace is finished",
/// `sv_game.c:289-290`).
pub(crate) fn clear_trace_flags() {
    // SAFETY: the adapter's own globals, written between C calls.
    with(|a| unsafe { (*a.globals()).trace_flags = 0 });
}

/// `globals->cdAudioTrack`, read and set to 0 (`SV_PutClientInServer`, `sv_client.c:1366-1371`).
pub(crate) fn take_cd_audio_track() -> c_int {
    // SAFETY: the adapter's own globals, between C calls.
    with(|a| unsafe { core::mem::take(&mut (*a.globals()).cdAudioTrack) }).unwrap_or(0)
}

/// `globals->trace_flags` as the game left it (`FTRACE_SIMPLEBOX` is the only bit the engine reads).
pub(crate) fn trace_flags() -> c_int {
    // SAFETY: the adapter's own globals, read between C calls.
    with(|a| unsafe { (*a.globals()).trace_flags }).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_buffers() {
        let b = InfoBuf::new(32);
        assert!(b.set("pmove", "1.0"));
        assert_eq!(b.text(), "\\pmove\\1.0");
        assert!(b.set("a", "b"));
        assert!(b.set("PMOVE", "2"));
        assert_eq!(b.text(), "\\a\\b\\PMOVE\\2");
        assert_eq!(info_get(&b.text(), "PMOVE"), "2");
        assert_eq!(info_get(&b.text(), "pmove"), "", "C compares keys exactly");
        assert!(!b.set("x", "a\\b"));
        assert!(!b.set("long", &"v".repeat(40)), "does not fit");
        assert!(b.set("a", ""));
        assert_eq!(b.text(), "\\PMOVE\\2");
    }

    /// `Info_ValueForKey` as `common/infostring.c:186-226` reads (S4 6e: the map cycle's rules).
    #[test]
    fn info_get_reads_as_c_does() {
        assert_eq!(info_get("\\a\\1\\minplayers\\4", "minplayers"), "4");
        assert_eq!(info_get("a\\1\\b\\2", "b"), "2", "the leading backslash is optional");
        assert_eq!(info_get("\\Name\\x", "name"), "", "keys are compared exactly");
        assert_eq!(info_get("\\a\\1", "b"), "");
        assert_eq!(info_get("\\a", "a"), "", "the string ends inside a key");
        assert_eq!(info_get("\\a\\", "a"), "");
        assert_eq!(info_get("", "a"), "");
    }

    #[test]
    fn c_text_cuts_at_nul() {
        let t = CText::from_bytes(b"ab\0cd");
        assert_eq!(t.bytes(), b"ab");
        assert_eq!(CText::default().bytes(), b"");
    }
}
