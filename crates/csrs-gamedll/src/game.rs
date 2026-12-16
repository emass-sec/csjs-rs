// SPDX-License-Identifier: GPL-3.0-or-later
//! [`CGame`]: the native `Game` events as calls through ReGameDLL's `DLL_FUNCTIONS` and `NEW_DLL_FUNCTIONS`.
//!
//! Each top-level call checks that the context's store is the one the game was hosted on, follows the C engine's
//! preparation (`globalvars_t::time` and `frametime` written, the game's `cvar_t`s brought in step), lends the engine
//! context for exactly that call (rule 4), logs it under the reference name (`dll.<name>`) with what it causes
//! nested one level deeper, and re-raises a panic a trampoline caught during it once C has returned (rule 5). The
//! class functions are called unlogged, as the reference log does not see them.
//!
//! The game's `SetAbsBox` and `OnFreeEntPrivateData` run nested inside engine services through the legacy hooks
//! ([`CGame::legacy_hooks`]), which the host installs on the engine (section 20).
//!
//! Scope of S4 task 6b: loading the library, `init`, the map load (`map_start`, the class step, `KeyValue`, `Spawn`,
//! `ServerActivate`), the frames without clients (`StartFrame`, `Think`, `Touch`, `Blocked`) and `ServerDeactivate`.
//! Player movement, the client events and the network events go through C in task 6c; until then `player_move`
//! reports itself and the client and network events keep the native defaults.

use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_int};
use core::ptr;
use std::rc::Rc;

use csrs_abi::tables::{DllFunctions, NewDllFunctions};
use csrs_abi::types::KeyValueData;
use csrs_game::net::{ClientData, EntityState, PackCandidate, ViewSets, WeaponData, MAX_WEAPONS};
use csrs_game::{ClientId, Context, EntFlags, EntityId, Game, LegacyHooks, ModelIndex, PlayerMoveState, Query, Record, Spawned, TraceResult, Vec3, VisSet};

use crate::active;
use crate::adapter::{self, Adapter, CText, Config};
use crate::engfuncs::{self, guard, pm_free_file, pm_load_file, pm_memfgets, sync_cvar};
use crate::heap::CHeap;
use crate::legacy::CLegacy;
use crate::library::{c_str_lossy, GameLibrary, OpenError, SharedObject};
use crate::region;
use crate::report;
use crate::store::CEdictStore;

/// Why the game library could not be hosted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// This thread already hosts a game library (rule 6).
    InUse,
    /// The library could not be opened.
    Open(OpenError),
    /// A required export or table is missing.
    Missing(&'static str),
    /// The `filesystem_stdio.so` of [`crate::Config::filesystem`] could not be prepared.
    FileSystem(String),
}

impl core::fmt::Display for LoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            LoadError::InUse => write!(f, "this thread already hosts a game library"),
            LoadError::Open(e) => write!(f, "{e}"),
            LoadError::Missing(s) => write!(f, "the library gave no {s}"),
            LoadError::FileSystem(m) => write!(f, "filesystem_stdio.so: {m}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// ReGameDLL hosted behind the native game interface.
pub struct CGame {
    lib: Rc<dyn GameLibrary>,
    dll: DllFunctions,
    new_dll: NewDllFunctions,
    /// The C-visible memory the game was hosted on, shared with the store (rule 7).
    heap: Rc<CHeap>,
    legacy: Rc<CLegacy>,
    /// The library lives as long as the process: what it has seen is leaked, never freed, when this game goes.
    process_global: bool,
    shut_down: Cell<bool>,
    hulls: [Option<(Vec3, Vec3)>; 4],
    max_clients: u8,
}

impl core::fmt::Debug for CGame {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CGame").field("library", &self.lib.describe()).finish_non_exhaustive()
    }
}

impl CGame {
    /// Opens the shared object at `path` and hosts it ([`CGame::new`]).
    pub fn open(path: &std::path::Path, store: &mut CEdictStore, config: Config) -> Result<CGame, LoadError> {
        let lib = SharedObject::open(path).map_err(LoadError::Open)?;
        CGame::new(Rc::new(lib), store, config)
    }

    /// Hosts `lib` with `store` as its edicts: the engine table and globals made, then `GiveFnptrsToDll`,
    /// `GetNewDLLFunctions` and `GetEntityAPI2`, in the C engine's order (`SV_LoadProgs`, `sv_game.c:5232-5310`).
    /// Install [`CGame::legacy_hooks`] on the engine before the first event: the game refuses to run without them.
    ///
    /// The game shares the store's memory: it stays allocated, and the thread's region installed, until both are
    /// gone; under a real library ([`GameLibrary::process_global`]) it is never freed (rule 7).
    pub fn new(lib: Rc<dyn GameLibrary>, store: &mut CEdictStore, config: Config) -> Result<CGame, LoadError> {
        if adapter::installed() {
            return Err(LoadError::InUse);
        }
        let process_global = lib.process_global();
        let (engfuncs, _) = engfuncs::build();
        let heap = Rc::clone(store.heap());
        for (p, n) in lib.readable_spans() {
            heap.mem.add_readable(p, n);
        }
        report::set_log(config.call_log);
        report::set_trace(config.trace);
        report::trace(&format!("hosting {}", lib.describe()));
        let a = Adapter::new(Rc::clone(&lib), Rc::clone(&heap), engfuncs, config);
        let globals = a.globals();
        let eng = a.engfuncs.as_ptr();
        let pm = a.pmove.as_ptr();
        // SAFETY: the adapter's own zeroed structs, from their raw allocations; C has not seen them yet.
        unsafe {
            (*globals).pStringBase = heap.string_base() as *const c_char;
            (*globals).maxEntities = heap.capacity() as c_int;
            (*pm).server = 1;
            (*pm).COM_LoadFile = Some(pm_load_file);
            (*pm).COM_FreeFile = Some(pm_free_file);
            (*pm).memfgets = Some(pm_memfgets);
            (*pm).movevars = a.pm_movevars.as_ptr();
            crate::pmove::install(pm);
        }
        adapter::install(a);
        // A failed load after `GiveFnptrsToDll` leaves the library holding `gpGlobals` and the engine table: under a
        // real library the adapter and the memory are leaked, never freed (rule 7, review C1).
        let fail = |e| {
            let a = adapter::uninstall();
            if process_global {
                core::mem::forget(a);
                core::mem::forget(Rc::clone(&heap));
            }
            Err(e)
        };
        // SAFETY: zeroed tables are valid (every slot `None`).
        let mut dll: DllFunctions = unsafe { core::mem::zeroed() };
        let mut new_dll: NewDllFunctions = unsafe { core::mem::zeroed() };
        // SAFETY: the table and globals live in the adapter for as long as the library may run (leaked under a real
        // library); the library's own loading calls do not call the engine, and nothing is lent to them.
        // The game opens `<cwd>/filesystem_stdio.so` during `GiveFnptrsToDll` (`FileSystem_Init`): one prepared there.
        let fs = match adapter::with(|a| a.config.filesystem.clone()).flatten() {
            Some(p) => match crate::fs::Prepared::new(&p) {
                Ok(f) => Some(f),
                Err(e) => return fail(LoadError::FileSystem(e)),
            },
            None => None,
        };
        report::trace("GiveFnptrsToDll");
        let given = match &fs {
            Some(f) => f.with_cwd(|| active::nothing_lent(|| unsafe { lib.give_fnptrs(eng, globals) })),
            None => Ok(active::nothing_lent(|| unsafe { lib.give_fnptrs(eng, globals) })),
        };
        drop(fs);
        match given {
            Ok(true) => {}
            Ok(false) => return fail(LoadError::Missing("GiveFnptrsToDll")),
            Err(e) => return fail(LoadError::FileSystem(e)),
        }
        report::trace("GetNewDLLFunctions");
        // SAFETY: writable tables of the C layout, copied into by the library.
        active::nothing_lent(|| unsafe { lib.new_dll_functions(ptr::addr_of_mut!(new_dll)) });
        report::trace("GetEntityAPI2");
        if !active::nothing_lent(|| unsafe { lib.entity_api(ptr::addr_of_mut!(dll)) }) {
            return fail(LoadError::Missing("DLL_FUNCTIONS (GetEntityAPI2)"));
        }
        adapter::with(|a| a.on_free = new_dll.pfnOnFreeEntPrivateData);
        // `Mod_InitStudioAPI` comes next in `SV_LoadProgs` (`sv_game.c:5300-5301`).
        if let Some(get) = lib.blending_interface() {
            crate::blend::init(get);
        }
        let legacy = Rc::new(CLegacy { set_abs_box: dll.pfnSetAbsBox, on_free: new_dll.pfnOnFreeEntPrivateData, live: Cell::new(true), attached: Cell::new(false), dll, mover: RefCell::new(None) });
        Ok(CGame { lib, dll, new_dll, heap, legacy, process_global, shut_down: Cell::new(false), hulls: [None; 4], max_clients: 0 })
    }

    /// **Compatibility only** (section 20): the game library's `OnFreeEntPrivateData` and `SetAbsBox`, which the engine
    /// must run nested where the C engine does. Install them with `Engine::set_legacy_hooks` before the first event.
    pub fn legacy_hooks(&self) -> Rc<dyn LegacyHooks<CEdictStore>> {
        self.legacy.clone()
    }

    /// The engine's bone source for hitbox traces: the game's own bone setup (`Server_GetBlendingInterface`), when
    /// the library gave one. Install it with `Engine::set_bones`; without it the engine refuses hitbox traces.
    pub fn bones(&self) -> Option<Box<dyn csrs_world::studio::Bones>> {
        adapter::with(|a| a.blend.active()).unwrap_or(false).then(|| Box::new(crate::blend::GameBones) as Box<dyn csrs_world::studio::Bones>)
    }

    /// What `GetHullBounds` answered for a hull at `init` (`None`: the engine's default stays).
    pub fn hull(&self, hull: usize) -> Option<(Vec3, Vec3)> {
        self.hulls.get(hull).copied().flatten()
    }

    /// The library's name.
    pub fn describe(&self) -> String {
        self.lib.describe()
    }

    /// The slot coverage table (`report::Report::coverage`) of this thread's report so far.
    pub fn coverage(&self) -> String {
        report::snapshot().coverage(&engfuncs::implemented())
    }

    /// The studio data blocks `GetModelPtr` handed out, and their bytes (one per model path, kept for the process).
    pub fn studio_usage(&self) -> (usize, usize) {
        adapter::with(|a| a.heap.mem.studio_usage()).unwrap_or((0, 0))
    }

    /// The texts the game gave `ServerCommand` (also queued in the engine's command buffer, S4 task 9).
    pub fn server_commands(&self) -> Vec<String> {
        adapter::with(|a| a.server_commands.clone()).unwrap_or_default()
    }

    /// The server info string the game wrote (`SetKeyValue` on the world's buffer).
    pub fn serverinfo(&self) -> String {
        adapter::with(|a| a.serverinfo.text()).unwrap_or_default()
    }

    /// `GetNewDLLFunctions`' table, for the tests.
    pub fn has_new_dll_functions(&self) -> bool {
        self.new_dll.pfnOnFreeEntPrivateData.is_some()
    }

    /// `NEW_DLL_FUNCTIONS::pfnGameShutdown`, which C calls when it unloads the library (`SV_UnloadProgs`). Called at
    /// most once, after the last map was deactivated, with no engine context published: an engine call from it is
    /// refused and counted (ReGameDLL's only shuts its file system down, `cbase.cpp:1612-1615`). Not called by
    /// `Drop`: the library is never unloaded, and a drop during a panic should not run more C.
    ///
    /// After it, every top-level call is refused (review L7).
    pub fn shutdown(&mut self) {
        self.shut_down.set(true);
        if let Some(f) = self.new_dll.pfnGameShutdown.take() {
            report::enter("new.GameShutdown", None, None);
            // SAFETY: the game's own no-argument function; nothing of the engine is lent while it runs.
            active::nothing_lent(|| unsafe { f() });
            report::exit();
            report::reraise_if_poisoned();
        }
    }

    /// The checks before every top-level call. A failure is a host error, so it panics in Rust, before any C frame:
    /// - the context's store must be the one the game was hosted on (review C1): the thread's region is the heap's;
    /// - the legacy hooks must be installed on the engine;
    /// - the game must not be shut down (review L7);
    /// - the adapter must not be poisoned by an earlier panic (rule 5).
    fn check(&self) {
        assert!(!report::is_poisoned(), "the game library adapter is poisoned by an earlier panic");
        assert!(region::current().base() == self.heap.region().base(), "CGame called with a context whose store is not the one it was hosted on");
        assert!(self.legacy.attached.get(), "CGame::legacy_hooks() must be installed on the engine (Engine::set_legacy_hooks) before the first event");
        assert!(!self.shut_down.get(), "CGame called after shutdown()");
    }
}

impl Drop for CGame {
    fn drop(&mut self) {
        // An engine that outlives the game must not call into it any more.
        self.legacy.live.set(false);
        let a = adapter::uninstall();
        if self.process_global {
            // The library keeps `gpGlobals`, `pStringBase`, `pmove`, its `cvar_t` pointers and its static `cvar_t.string`
            // redirections for the rest of the process: everything it has seen is leaked on purpose (rule 7).
            core::mem::forget(a);
            core::mem::forget(Rc::clone(&self.heap));
        }
    }
}

/// The edict pointer of a live handle (null for a stale one).
fn ed(e: EntityId) -> *mut csrs_abi::types::Edict {
    region::current().ptr_for(Some(e))
}

fn tag(e: EntityId) -> Option<(u16, u32)> {
    Some((e.index(), e.serial()))
}

/// The C engine's preparation before a call into the game: the time globals, and the `cvar_t`s the game holds
/// brought in step with the engine (in C they are the engine's own variables). The engine is asked outside the
/// adapter's borrow, as its borrow rule requires (review L5).
fn prepare<C: Query<Store = CEdictStore> + ?Sized>(cx: &C) {
    let (time, frametime) = (cx.time() as f32, cx.frame_time() as f32);
    adapter::with(|a| {
        let g = a.globals();
        // SAFETY: the adapter's own globals, from its raw allocation; C does not run.
        unsafe {
            (*g).time = time;
            (*g).frametime = frametime;
        }
    });
    sync_cvars(cx);
}

/// The game's `cvar_t`s brought in step with the engine's variables (in C they are the engine's own). Also run when
/// an engine service the game called may have set variables before C reads them again (S4 task 9: an `exec` inside
/// `ServerExecute` sets `bot_enable`, which the game reads as soon as the call returns).
pub(crate) fn sync_cvars<C: Query<Store = CEdictStore> + ?Sized>(cx: &C) {
    let generation = cx.cvar_generation();
    let names = adapter::with(|a| {
        // No variable changed and none was linked since the last copy: the mirrors already match (`sync_cvar` would
        // write nothing). Measured at 40% of a frame's work when copied before every call (S4 6c, client_net).
        let key = (generation, a.cvars.len());
        if a.cvars_synced == Some(key) {
            return Vec::new();
        }
        a.cvars_synced = Some(key);
        a.cvars.iter().map(|l| l.name.clone()).collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if names.is_empty() {
        return;
    }
    report::cvar_sync(names.len());
    let values: Vec<_> = names.iter().map(|n| cx.cvar(n)).collect();
    adapter::with(|a| {
        for (l, v) in a.cvars.iter_mut().zip(values) {
            if let Some(v) = v {
                sync_cvar(l, &v.string, v.value);
            }
        }
    });
}

impl CGame {
    /// A logged top-level call into the game.
    fn call<C: Context<Store = CEdictStore>, R>(&self, cx: &mut C, name: &str, ent: Option<(u16, u32)>, f: impl FnOnce() -> R) -> R {
        self.call_arg(cx, name, ent, None, f)
    }

    /// [`CGame::call`] with the main argument in the log.
    fn call_arg<C: Context<Store = CEdictStore>, R>(&self, cx: &mut C, name: &str, ent: Option<(u16, u32)>, arg: Option<&str>, f: impl FnOnce() -> R) -> R {
        self.check();
        call_in(cx, name, ent, arg, f)
    }

    /// An unlogged call into the game with the context lent (a class function).
    fn quiet<C: Context<Store = CEdictStore>, R>(&self, cx: &mut C, f: impl FnOnce() -> R) -> R {
        self.check();
        prepare(cx);
        let r = active::with_active(cx, f);
        report::reraise_if_poisoned();
        r
    }
}

impl CGame {
    /// `pfnKeyValue` with a `KeyValueData` on the stack, as `SV_ParseEdict` passes it; `true` when handled.
    fn key_value_c<C: Context<Store = CEdictStore>>(&mut self, cx: &mut C, e: EntityId, class: Option<&str>, key: &str, value: &str) -> bool {
        let (Some(f), p) = (self.dll.pfnKeyValue, ed(e)) else { return false };
        if p.is_null() {
            return false;
        }
        let class_name = class;
        let class = class.map(CText::new);
        let (k, v) = (CText::new(key), CText::new(value));
        let mut kvd = KeyValueData {
            szClassName: class.as_ref().map_or(ptr::null_mut(), |c| c.as_ptr() as *mut c_char),
            szKeyName: k.as_ptr() as *mut c_char,
            szValue: v.as_ptr() as *mut c_char,
            fHandled: 0,
        };
        let kp = ptr::addr_of_mut!(kvd);
        // SAFETY: the game's KeyValue on a live record and a `KeyValueData` that outlives the call.
        self.call_arg(cx, "dll.KeyValue", tag(e), Some(&format!("{key}={value}")), || unsafe { f(p, kp) });
        let at = report::last_exited();
        report::set_fact(at, "r.handled", kvd.fHandled.to_string());
        // `szClassName`, as the spy writes it: the text, or null (S4-R R4: compared, not dropped).
        report::set_fact(at, "a.cls", class_name.unwrap_or("null").to_owned());
        kvd.fHandled != 0
    }

    fn simple<C: Context<Store = CEdictStore>>(&self, cx: &mut C, name: &str, f: Option<unsafe extern "C" fn()>) {
        if let Some(f) = f {
            // SAFETY: a no-argument function of the game's table.
            self.call(cx, name, None, || unsafe { f() });
        }
    }

    fn on_edict<C: Context<Store = CEdictStore>>(&self, cx: &mut C, name: &str, e: EntityId, f: Option<unsafe extern "C" fn(*mut csrs_abi::types::Edict)>) {
        let p = ed(e);
        if let (Some(f), false) = (f, p.is_null()) {
            // SAFETY: the game's function on a live record of the block.
            self.call(cx, name, tag(e), || unsafe { f(p) });
        }
    }

    fn pair<C: Context<Store = CEdictStore>>(&self, cx: &mut C, name: &str, e: EntityId, other: EntityId, f: Option<unsafe extern "C" fn(*mut csrs_abi::types::Edict, *mut csrs_abi::types::Edict)>) {
        let (p, q) = (ed(e), ed(other));
        if let (Some(f), false, false) = (f, p.is_null(), q.is_null()) {
            // SAFETY: the game's function on two live records of the block.
            self.call(cx, name, tag(e), || unsafe { f(p, q) });
        }
    }

    /// A logged network-frame call into the game: the engine's read-only query lent instead of a context
    /// (`active::with_query_lent`), so an engine slot that would change the simulation is refused.
    fn net_call<Q: Query<Store = CEdictStore>, R>(&self, q: &mut Q, name: &str, ent: Option<(u16, u32)>, f: impl FnOnce() -> R) -> R {
        self.check();
        prepare(q);
        report::enter(name, ent, None);
        let r = active::with_query_lent(q, f);
        report::exit();
        report::reraise_if_poisoned();
        r
    }

    fn description<C: Context<Store = CEdictStore>>(&self, cx: &mut C) -> Option<String> {
        let f = self.dll.pfnGetGameDescription?;
        // SAFETY: returns the game's static string.
        let d = self.call(cx, "dll.GetGameDescription", None, || unsafe { c_str_lossy(f()) });
        report::set_fact(report::last_exited(), "r.r", d.clone().unwrap_or_else(|| "null".into()));
        report::note(format!("GetGameDescription: {}", d.as_deref().unwrap_or_default()));
        d
    }
}

impl<C: Context<Store = CEdictStore>> Game<C> for CGame {
    /// `SV_LoadProgs` onwards (`sv_game.c:5320-5338`): `GetGameDescription`, `GameInit`, `GetHullBounds` for the
    /// four hulls and `PM_Init` (`SV_InitClientMove`, `sv_pmove.c:440-491`), then `RegisterEncoders`.
    fn init(&mut self, cx: &mut C) {
        self.max_clients = cx.max_clients();
        let mc = self.max_clients;
        adapter::with(|a| {
            a.max_clients = usize::from(mc);
            a.client_info = (0..mc).map(|_| adapter::InfoBuf::new(adapter::USERINFO_SIZE)).collect();
            // SAFETY: the adapter's own globals; C does not run.
            unsafe { (*a.globals()).maxClients = c_int::from(mc) };
        });
        self.description(cx);
        self.simple(cx, "dll.GameInit", self.dll.pfnGameInit);
        if let Some(f) = self.dll.pfnGetHullBounds {
            let mut hulls = self.hulls;
            for (h, hull) in hulls.iter_mut().enumerate() {
                let (mut mins, mut maxs) = (csrs_game::DEFAULT_PLAYER_HULLS.0[h], csrs_game::DEFAULT_PLAYER_HULLS.1[h]);
                let (pmin, pmax) = (mins.as_mut_ptr(), maxs.as_mut_ptr());
                // SAFETY: two writable `vec3_t`s for the call. As in C, they hold the engine's defaults and the
                // game overwrites the hulls it answers; a hull it does not answer (0) keeps the engine's default
                // (`None` here). ReGameDLL writes only the hulls it answers.
                let r = self.call(cx, "dll.GetHullBounds", None, || unsafe { f(h as c_int, pmin, pmax) });
                let at = report::last_exited();
                report::set_fact(at, "a.hull", h.to_string());
                report::set_fact(at, "r.r", r.to_string());
                report::set_fact(at, "r.mins", report::vec3(mins));
                report::set_fact(at, "r.maxs", report::vec3(maxs));
                *hull = (r != 0).then_some((mins, maxs));
            }
            self.hulls = hulls;
        }
        if let Some(f) = self.dll.pfnPM_Init {
            let hulls = self.hulls;
            let pm = adapter::with(|a| {
                let pm = a.pmove.as_ptr();
                // SAFETY: the adapter's own `playermove_t`; C does not run.
                unsafe {
                    for (h, b) in hulls.iter().enumerate() {
                        if let Some((mins, maxs)) = b {
                            (*pm).player_mins[h] = *mins;
                            (*pm).player_maxs[h] = *maxs;
                        }
                    }
                }
                pm
            });
            if let Some(pm) = pm {
                // SAFETY: the game keeps the pointer (`pmove`); the struct lives as long as the adapter, and the game
                // is not called after the adapter is gone.
                self.call(cx, "dll.PM_Init", None, || unsafe { f(pm) });
            }
        }
        self.simple(cx, "dll.RegisterEncoders", self.dll.pfnRegisterEncoders);
    }

    fn take_cd_audio_track(&mut self) -> i32 {
        adapter::take_cd_audio_track()
    }

    fn hull_bounds(&self, hull: usize) -> Option<(Vec3, Vec3)> {
        self.hulls.get(hull).copied().flatten()
    }

    /// `SV_ClearGameState`'s `ResetGlobalState` (`sv_save.c:2023-2029`), then `SV_SpawnServer`'s globals
    /// (`sv_init.c:1006-1008`: `deathmatch` is 1 with more than one client and no `coop`) and
    /// `GetGameDescription` (`sv_init.c:966`), and `SV_SpawnEntities`' `mapname` (`sv_game.c:5138-5140`).
    ///
    /// The reference run calls `ResetGlobalState` twice here, and this once. Explained by the independent review
    /// (8.1, from Xash's host state machine): `map` runs `COM_LoadLevel`, which calls `SV_ShutdownGame` itself
    /// (`host_state.c:88`) → `SV_ClearGameState` → `pfnResetGlobalState` (`sv_init.c:761-764`, `sv_save.c:2023-2029`);
    /// the frame loop's `STATE_GAME_SHUTDOWN` then runs `Host_ShutdownGame` → `SV_ShutdownGame` again
    /// (`host_state.c:169-170`, `:222-223`), the second call; then `SV_SpawnServer`. ReGameDLL's function clears its
    /// global-state list and sets one flag (`dlls/saverestore.cpp:1101-1107`): twice equals once.
    fn map_start(&mut self, cx: &mut C) {
        let name = cx.map_name().to_owned();
        let mc = cx.max_clients();
        adapter::with(|a| {
            let mapname = a.set_map_name(&name);
            let g = a.globals();
            // SAFETY: the adapter's own globals; C does not run.
            unsafe {
                (*g).mapname = mapname;
                (*g).startspot = 0;
                (*g).deathmatch = if mc > 1 { 1.0 } else { 0.0 };
                (*g).coop = 0.0;
                (*g).maxClients = c_int::from(mc);
            }
        });
        self.simple(cx, "dll.ResetGlobalState", self.dll.pfnResetGlobalState);
        // "Let's not have any servers with no name" (`sv_init.c:963-965`): only while `hostname` is empty, so on the
        // first map and not on a level change (task 6c, the level-change log); then the hostname is the description.
        if cx.cvar_string("hostname").is_empty() {
            if let Some(d) = self.description(cx) {
                cx.cvar_set("hostname", &d);
            }
        }
    }

    /// The class step of `SV_ParseEdict` (`sv_game.c:4897-4960`): `KeyValue("classname")` with no class name first
    /// (the game must handle it, else C stops with `Host_Error`), the class name read back from the record (the
    /// game may change it), then `SV_AllocPrivateData`: the class function, else the `custom` export followed by
    /// `KeyValue("customclass")`, else the slot is freed.
    fn create(&mut self, cx: &mut C, e: EntityId, classname: &str) -> bool {
        if !self.key_value_c(cx, e, None, "classname", classname) {
            report::note(format!("the game did not handle the classname \"{classname}\" (Host_Error in C)"));
            return false;
        }
        let cls = cx.ent(e).map(|r| cx.string_bytes(r.classname()).into_owned()).unwrap_or_default();
        let i = usize::from(e.index());
        if self.quiet(cx, || guard("class", false, || engfuncs::run_class(i, &cls))) {
            return true;
        }
        if self.quiet(cx, || guard("class", false, || engfuncs::run_class(i, b"custom"))) {
            self.key_value_c(cx, e, Some("custom"), "customclass", &String::from_utf8_lossy(&cls));
            return true;
        }
        report::note(format!("no spawn function for \"{}\"", String::from_utf8_lossy(&cls)));
        false
    }

    /// `pfnKeyValue` for one map key, with the class name the record has now.
    fn key_value(&mut self, cx: &mut C, e: EntityId, key: &str, value: &str) -> bool {
        let cls = cx.ent(e).map(|r| cx.string(r.classname()).into_owned()).unwrap_or_default();
        self.key_value_c(cx, e, Some(&cls), key, value)
    }

    /// `pfnSpawn`: -1 asks the engine to free the entity.
    fn spawn(&mut self, cx: &mut C, e: EntityId) -> Spawned {
        let p = ed(e);
        let Some(f) = self.dll.pfnSpawn else { return Spawned::Keep };
        if p.is_null() {
            return Spawned::Keep;
        }
        // SAFETY: the game's Spawn on a live record.
        let r = self.call(cx, "dll.Spawn", tag(e), || unsafe { f(p) });
        let at = report::last_exited();
        report::set_fact(at, "r.r", r.to_string());
        report::state_facts(at, "r.st.", &*cx, e, &report::SPAWN_STATE);
        if r == -1 {
            Spawned::Reject
        } else {
            Spawned::Keep
        }
    }

    /// `pfnServerActivate(edicts, numEntities, maxclients)` (`sv_init.c:578-600`).
    fn activate(&mut self, cx: &mut C, max_clients: u8) {
        let Some(f) = self.dll.pfnServerActivate else { return };
        let mut last = usize::from(max_clients);
        let mut it = cx.next_entity(None);
        while let Some(id) = it {
            last = last.max(usize::from(id.index()));
            it = cx.next_entity(Some(id));
        }
        let base = region::current().base();
        let count = (last + 1) as c_int;
        // SAFETY: the block's base and the number of slots in play, as C passes them.
        self.call(cx, "dll.ServerActivate", None, || unsafe { f(base, count, c_int::from(max_clients)) });
        let at = report::last_exited();
        report::set_fact(at, "a.count", count.to_string());
        report::set_fact(at, "a.map", cx.map_name().to_owned());
        report::set_fact(at, "a.maxclients", max_clients.to_string());
    }

    fn deactivate(&mut self, cx: &mut C) {
        self.simple(cx, "dll.ServerDeactivate", self.dll.pfnServerDeactivate);
    }

    fn start_frame(&mut self, cx: &mut C) {
        crate::animtrace::frame(cx.time());
        self.simple(cx, "dll.StartFrame", self.dll.pfnStartFrame);
    }

    fn think(&mut self, cx: &mut C, e: EntityId) {
        self.on_edict(cx, "dll.Think", e, self.dll.pfnThink);
    }

    /// `SV_Impact`: the contact copied to the trace globals (`SV_CopyTraceToGlobal`; no entity reads as the world),
    /// then `pfnTouch`. C always passes an edict as `trace_ent`, the hit slot's even if it was freed since; so does this
    /// (review L6), rather than null.
    fn touch(&mut self, cx: &mut C, e: EntityId, other: EntityId, contact: &TraceResult) {
        self.check();
        ev_touch(&self.dll, cx, e, other, contact);
    }

    fn blocked(&mut self, cx: &mut C, e: EntityId, other: EntityId) {
        self.pair(cx, "dll.Blocked", e, other, self.dll.pfnBlocked);
    }

    /// `pfnClientConnect` as `SV_New_f` calls it (`sv_client.c:1550-1582`): the name cut to 31 bytes, the address as
    /// `NET_AdrToString` writes it, and a 128-byte reason the game may overwrite, pre-filled with C's default.
    fn client_connect(&mut self, cx: &mut C, c: ClientId, name: &str) -> Result<(), String> {
        let (Some(f), Some(e)) = (self.dll.pfnClientConnect, cx.client_entity(c)) else { return Ok(()) };
        let p = ed(e);
        if p.is_null() {
            return Ok(());
        }
        let cut = name.len().min(31);
        let mut cut_at = cut;
        while !name.is_char_boundary(cut_at) {
            cut_at -= 1;
        }
        let name_c = CText::new(&name[..cut_at]);
        let addr = CText::new(&cx.client_address(c));
        let mut reason = [0 as c_char; 128];
        for (d, s) in reason.iter_mut().zip(b"Connection rejected by game\n") {
            *d = *s as c_char;
        }
        let rp = reason.as_mut_ptr();
        // SAFETY: the game's function on a live record, two C strings and a writable 128-byte buffer for the call.
        let ok = self.call_arg(cx, "dll.ClientConnect", tag(e), Some(&name[..cut_at]), || unsafe { f(p, name_c.as_ptr(), addr.as_ptr(), rp) });
        if ok != 0 {
            return Ok(());
        }
        reason[127] = 0;
        // SAFETY: NUL-terminated just above.
        Err(unsafe { c_str_lossy(reason.as_ptr()) }.unwrap_or_default())
    }

    fn client_put_in_server(&mut self, cx: &mut C, c: ClientId) {
        if let Some(e) = cx.client_entity(c) {
            self.on_edict(cx, "dll.ClientPutInServer", e, self.dll.pfnClientPutInServer);
        }
    }

    /// `pfnInconsistentFile` (`sv_custom.c:172-183`): nonzero drops the client, with the game's message (which may be
    /// empty) from a 256-byte buffer that starts empty.
    fn inconsistent_file(&mut self, cx: &mut C, c: ClientId, file: &str) -> Option<String> {
        let (Some(f), Some(e)) = (self.dll.pfnInconsistentFile, cx.client_entity(c)) else { return None };
        let p = ed(e);
        if p.is_null() {
            return None;
        }
        let name = CText::new(file);
        let mut msg = [0 as c_char; 256];
        let mp = msg.as_mut_ptr();
        // SAFETY: the game's function on a live record, a C string and a writable 256-byte buffer for the call.
        let r = self.call_arg(cx, "dll.InconsistentFile", tag(e), Some(file), || unsafe { f(p, name.as_ptr(), mp) });
        msg[255] = 0;
        // SAFETY: NUL-terminated just above.
        (r != 0).then(|| unsafe { c_str_lossy(msg.as_ptr()) }.unwrap_or_default())
    }

    fn client_disconnect(&mut self, cx: &mut C, c: ClientId) {
        if let Some(e) = cx.client_entity(c) {
            self.on_edict(cx, "dll.ClientDisconnect", e, self.dll.pfnClientDisconnect);
        }
    }

    fn client_kill(&mut self, cx: &mut C, c: ClientId) {
        if let Some(e) = cx.client_entity(c) {
            self.on_edict(cx, "dll.ClientKill", e, self.dll.pfnClientKill);
        }
    }

    /// `pfnClientUserInfoChanged(cl->edict, cl->userinfo)` (`sv_client.c:1853`): the adapter's copy of the client's
    /// userinfo is replaced first, so the buffer the game gets (and later finds with `GetInfoKeyBuffer`) is current.
    fn userinfo_changed(&mut self, cx: &mut C, c: ClientId, info: &str) {
        self.check();
        ev_userinfo_changed(&self.dll, cx, c, info);
    }

    /// `SV_ExecuteClientCommand` for a command the engine does not handle: `Cmd_TokenizeString` (the game reads the
    /// tokens back with `Cmd_Argc`/`Cmd_Argv`/`Cmd_Args`), then `pfnClientCommand(cl->edict)` (`sv_client.c:3153`).
    fn client_command(&mut self, cx: &mut C, c: ClientId, text: &str) {
        let (Some(f), Some(e)) = (self.dll.pfnClientCommand, cx.client_entity(c)) else { return };
        let p = ed(e);
        if p.is_null() {
            return;
        }
        let (argv, args) = csrs_signon::cmd::tokenize_with_args(text.as_bytes());
        adapter::with(|a| {
            a.cmd_argv = argv.iter().map(|t| CText::from_bytes(t)).collect();
            a.cmd_args = args.map(|i| CText::from_bytes(&text.as_bytes()[i..])).or_else(|| (!argv.is_empty()).then(|| CText::new("")));
        });
        // SAFETY: the game's function on a live record.
        self.call_arg(cx, "dll.ClientCommand", tag(e), Some(text.trim_end()), || unsafe { f(p) });
    }

    /// `pfnCmdStart(cl->edict, ucmd, random_seed)` (`sv_pmove.c:926`).
    fn cmd_start(&mut self, cx: &mut C, c: ClientId, cmd: &csrs_game::UserCmd, seed: u32) {
        self.check();
        ev_cmd_start(&self.dll, cx, c, cmd, seed);
    }

    fn pre_think(&mut self, cx: &mut C, c: ClientId) {
        if let Some(e) = cx.client_entity(c) {
            crate::animtrace::call("dll.PlayerPreThink", ed(e), (e.index(), e.serial()), cx.time(), false, None);
            self.on_edict(cx, "dll.PlayerPreThink", e, self.dll.pfnPlayerPreThink);
        }
    }

    fn post_think(&mut self, cx: &mut C, c: ClientId) {
        if let Some(e) = cx.client_entity(c) {
            self.on_edict(cx, "dll.PlayerPostThink", e, self.dll.pfnPlayerPostThink);
            crate::animtrace::call("dll.PlayerPostThink", ed(e), (e.index(), e.serial()), cx.time(), true, None);
        }
    }

    fn cmd_end(&mut self, cx: &mut C, c: ClientId) {
        self.check();
        ev_cmd_end(&self.dll, cx, c);
    }

    /// `AllowLagCompensation`: [`ev_allow_lag_compensation`].
    fn allow_lag_compensation(&mut self, cx: &mut C) -> bool {
        self.check();
        ev_allow_lag_compensation(&self.dll, cx)
    }

    /// A console line: one of the game's registered commands, called with the line tokenized (S4 task 9).
    fn server_command(&mut self, cx: &mut C, line: &str) -> bool {
        self.check();
        ev_server_command(cx, line)
    }

    /// `PM_Move`: [`ev_player_move`].
    fn player_move(&mut self, cx: &mut C, c: ClientId, mv: &mut PlayerMoveState) {
        self.check();
        ev_player_move(self.dll.pfnPM_Move, cx, c, mv, &self.legacy.mover);
    }

    // ---- the network frame: the library's own functions, with the query lent (`game-interface.md` 18.8) ----

    /// `SV_CreateBaseline` (`sv_init.c:474-505`): the slot's number and entity type (a beam for `FL_CUSTOMENTITY`)
    /// set first, then `pfnCreateBaseline(player, entnum, base, edict, playermodel, host.player_mins[0],
    /// host.player_maxs[0])`. The two hull vectors go as pointers, as Xash passes them; ReGameDLL declares them as
    /// `Vector` by value (`csrs-abi/src/tables.rs` note), so a player's baseline box is read from the pointer words and
    /// what follows them on the stack, with the C engine too.
    fn baseline<Q: Query<Store = CEdictStore>>(&mut self, q: &mut Q, e: EntityId, player: bool, player_model: ModelIndex, hull: (Vec3, Vec3)) -> EntityState {
        let (Some(f), p) = (self.dll.pfnCreateBaseline, ed(e)) else { return EntityState::default() };
        if p.is_null() {
            return EntityState::default();
        }
        let beam = q.ent(e).is_some_and(|r| r.flags().contains(EntFlags::CUSTOMENTITY));
        let Some((base, mins, maxs)) = adapter::with(|a| {
            let (base, h) = (a.net_state.as_ptr(), a.baseline_hull.as_ptr());
            // SAFETY: the adapter's own structures, from their raw allocations; C does not run.
            unsafe {
                base.write(csrs_abi::types::EntityState { number: i32::from(e.index()), entityType: if beam { 2 } else { 1 }, ..Default::default() });
                h.write([hull.0, hull.1]);
                (base, ptr::addr_of_mut!((*h)[0]).cast::<f32>(), ptr::addr_of_mut!((*h)[1]).cast::<f32>())
            }
        }) else {
            return EntityState::default();
        };
        let (pl, idx, model) = (c_int::from(player), c_int::from(e.index()), c_int::from(player_model.0));
        // SAFETY: the game's function on a live record, with the adapter's structures.
        self.net_call(q, "dll.CreateBaseline", tag(e), || unsafe { f(pl, idx, base, p, model, mins, maxs) });
        // SAFETY: as above; C has returned.
        crate::netstate::entity_state(unsafe { &*base })
    }

    /// `pfnSetupVisibility(cl->pViewEntity, cl->edict, &pvs, &pas)` (`sv_frame.c:85`, `:622`). The game answers
    /// with the buffers of `SetFatPVS`/`SetFatPAS`, or null for "everything"; they are kept for `AddToFullPack`.
    fn setup_visibility<Q: Query<Store = CEdictStore>>(&mut self, q: &mut Q, viewer: ClientId) -> ViewSets {
        let (Some(f), Some(client)) = (self.dll.pfnSetupVisibility, q.client_entity(viewer)) else { return ViewSets::default() };
        let view = q.view_entity(viewer).map_or(ptr::null_mut(), ed);
        let (mut pvs, mut pas): (*mut u8, *mut u8) = (ptr::null_mut(), ptr::null_mut());
        let (pp, pa) = (ptr::addr_of_mut!(pvs), ptr::addr_of_mut!(pas));
        // SAFETY: the game's function on live records, writing the two pointers on this stack.
        self.net_call(q, "dll.SetupVisibility", tag(client), || unsafe { f(view, ed(client), pp, pa) });
        adapter::with(|a| {
            a.view_sets = (pvs, pas);
            let set = |p: *mut u8| -> Option<VisSet> {
                if p.is_null() {
                    None
                } else if ptr::eq(p, a.fat_pvs.as_ptr().cast::<u8>()) {
                    a.fat_sets[0].clone()
                } else if ptr::eq(p, a.fat_pas.as_ptr().cast::<u8>()) {
                    a.fat_sets[1].clone()
                } else {
                    report::note("SetupVisibility answered a set that is not SetFatPVS/SetFatPAS's: everything visible to the engine".to_owned());
                    None
                }
            };
            ViewSets { pvs: set(pvs), pas: set(pas) }
        })
        .unwrap_or_default()
    }

    /// `pfnAddToFullPack(state, e, ent, host, sv.hostflags, player, pset)` (`sv_frame.c:122`), with the set the
    /// game's `SetupVisibility` answered (the PAS for `EF_REQUEST_PHS`). The state is zeroed first (C reuses frame
    /// memory; ReGameDLL clears it itself, `client.cpp:4794`).
    fn add_to_full_pack<Q: Query<Store = CEdictStore>>(&mut self, q: &mut Q, c: &PackCandidate, _sets: &ViewSets) -> Option<EntityState> {
        let (f, host) = (self.dll.pfnAddToFullPack?, q.client_entity(c.viewer)?);
        let p = ed(c.entity);
        if p.is_null() {
            return None;
        }
        let (state, pset) = adapter::with(|a| {
            let s = a.net_state.as_ptr();
            // SAFETY: the adapter's own structure; C does not run.
            unsafe { s.write(Default::default()) };
            (s, if c.use_pas { a.view_sets.1 } else { a.view_sets.0 })
        })?;
        let (idx, flags, player) = (c_int::from(c.entity.index()), c.host_flags, c_int::from(c.player));
        // SAFETY: the game's function on live records, the adapter's state and the game's own set buffer.
        let sent = self.net_call(q, "dll.AddToFullPack", tag(c.entity), || unsafe { f(state, idx, p, ed(host), flags, player, pset) });
        // SAFETY: as above; C has returned.
        (sent != 0).then(|| crate::netstate::entity_state(unsafe { &*state }))
    }

    /// `pfnUpdateClientData(clent, FCL_LOCAL_WEAPONS, &frame->clientdata)` on a zeroed structure (`sv_frame.c:556-559`).
    fn client_data<Q: Query<Store = CEdictStore>>(&mut self, q: &mut Q, c: ClientId, local_weapons: bool) -> ClientData {
        let (Some(f), Some(e)) = (self.dll.pfnUpdateClientData, q.client_entity(c)) else { return ClientData::default() };
        let Some(cd) = adapter::with(|a| {
            let cd = a.net_client.as_ptr();
            // SAFETY: the adapter's own structure; all-zero is a valid `clientdata_t`.
            unsafe { cd.write_bytes(0, 1) };
            cd
        }) else {
            return ClientData::default();
        };
        let lw = c_int::from(local_weapons);
        crate::animtrace::call("dll.UpdateClientData", ed(e), (e.index(), e.serial()), q.time(), false, None);
        // SAFETY: the game's function on a live record and the adapter's structure.
        self.net_call(q, "dll.UpdateClientData", tag(e), || unsafe { f(ed(e), lw, cd) });
        // SAFETY: as above; C has returned.
        crate::netstate::client_data(unsafe { &*cd })
    }

    /// `pfnGetWeaponData(clent, frame->weapondata)` (`sv_frame.c:581`): no weapon block when it answers 0. The
    /// array is zeroed first (C's frame memory is not; ReGameDLL clears it itself, `client.cpp:5131`, `:5191`).
    fn weapon_data<Q: Query<Store = CEdictStore>>(&mut self, q: &mut Q, c: ClientId) -> Option<Box<[WeaponData; MAX_WEAPONS]>> {
        let (f, e) = (self.dll.pfnGetWeaponData?, q.client_entity(c)?);
        let wd = adapter::with(|a| {
            let wd = a.net_weapons.as_ptr();
            // SAFETY: the adapter's own array; all-zero is a valid `weapon_data_t`.
            unsafe { wd.write_bytes(0, 1) };
            wd
        })?;
        // SAFETY: the game's function on a live record and the adapter's array.
        let any = self.net_call(q, "dll.GetWeaponData", tag(e), || unsafe { f(ed(e), wd.cast()) });
        if any == 0 {
            return None;
        }
        // SAFETY: as above; C has returned.
        let w = unsafe { &*wd };
        Some(Box::new(core::array::from_fn(|i| crate::netstate::weapon_data(&w[i]))))
    }
}

// ---- the event calls shared by `CGame` and the legacy hooks' nested events (S4 task 9) ----

/// The context the adapter's event calls take: any lifetime, so a top-level call and a nested one both fit.
pub(crate) type AnyCx<'a> = dyn Context<Store = CEdictStore> + 'a;

/// A logged call into the game with `cx` lent (rule 4): the C engine's preparation, the log entry under `name`, and
/// a panic a trampoline caught re-raised once C has returned (rule 5). The top-level checks are the caller's.
pub(crate) fn call_in<R>(cx: &mut AnyCx<'_>, name: &str, ent: Option<(u16, u32)>, arg: Option<&str>, f: impl FnOnce() -> R) -> R {
    prepare(&*cx);
    report::enter(name, ent, arg);
    if report::logging() {
        report::fact("t", report::num(cx.time() as f32));
    }
    let r = active::with_active(cx, f);
    report::exit();
    report::reraise_if_poisoned();
    r
}

/// A game function on one live record.
pub(crate) fn ev_edict(cx: &mut AnyCx<'_>, name: &str, e: EntityId, f: Option<unsafe extern "C" fn(*mut csrs_abi::types::Edict)>) {
    let p = ed(e);
    if let (Some(f), false) = (f, p.is_null()) {
        // SAFETY: the game's function on a live record of the block.
        call_in(cx, name, tag(e), None, || unsafe { f(p) });
    }
}

/// A game function on a client's player record.
pub(crate) fn ev_client(cx: &mut AnyCx<'_>, name: &str, c: ClientId, f: Option<unsafe extern "C" fn(*mut csrs_abi::types::Edict)>) {
    if let Some(e) = cx.client_entity(c) {
        ev_edict(cx, name, e, f);
    }
}

/// `SV_Impact`: the contact copied to the trace globals (`SV_CopyTraceToGlobal`; no entity reads as the world),
/// then `pfnTouch`. C always passes an edict as `trace_ent`, the hit slot's even if it was freed since; so does this
/// (review L6), rather than null.
pub(crate) fn ev_touch(dll: &DllFunctions, cx: &mut AnyCx<'_>, e: EntityId, other: EntityId, contact: &TraceResult) {
    let r = region::current();
    let hit = contact.hit.map_or(r.ptr(0), |h| r.ptr(usize::from(h.index())));
    // `SV_Impact` copies the contact with `SV_CopyTraceToGlobal`, which also clears `trace_flags`.
    adapter::copy_trace_to_globals(contact, hit);
    let (p, q) = (ed(e), ed(other));
    if let (Some(f), false, false) = (dll.pfnTouch, p.is_null(), q.is_null()) {
        // The other edict as the spy writes it, before the call (the touch may free it).
        let o = report::logging().then(|| crate::engfuncs::edict_text(&*cx, q));
        // SAFETY: the game's function on two live records of the block.
        call_in(cx, "dll.Touch", tag(e), None, || unsafe { f(p, q) });
        if let Some(o) = o {
            report::set_fact(report::last_exited(), "a.o", o);
        }
    }
}

/// `pfnCmdStart(cl->edict, ucmd, random_seed)` (`sv_pmove.c:926`).
pub(crate) fn ev_cmd_start(dll: &DllFunctions, cx: &mut AnyCx<'_>, c: ClientId, cmd: &csrs_game::UserCmd, seed: u32) {
    let (Some(f), Some(e)) = (dll.pfnCmdStart, cx.client_entity(c)) else { return };
    let p = ed(e);
    if p.is_null() {
        return;
    }
    // Every byte the game is given is written, padding zero (S4-R R5, review M1): the buffer is the i386 image, and the
    // log below records the same bytes.
    let ucmd = UserCmdImage(usercmd_bytes(&csrs_pmove_world::c_usercmd(cmd)));
    let up = ucmd.0.as_ptr().cast::<csrs_abi::pm::UserCmd>();
    crate::animtrace::call("dll.CmdStart", p, (e.index(), e.serial()), cx.time(), false, Some(&ucmd.0));
    // SAFETY: the game's function on a live record and a 4-aligned, fully initialized 52-byte `usercmd_t` image on
    // the stack for the call (the layout is the same on i386 and x86-64: `UserCmdImage`'s assertion).
    call_in(cx, "dll.CmdStart", tag(e), None, || unsafe { f(p, up, seed) });
    if report::logging() {
        // The spy's record: the seed, and the command's 52 bytes as hex (S4 task 9, the bots' commands).
        let at = report::last_exited();
        report::set_fact(at, "a.seed", seed.to_string());
        report::set_fact(at, "a.cmd", ucmd.0.iter().map(|b| format!("{b:02x}")).collect());
    }
}

/// A `usercmd_t` as bytes, aligned for the struct.
#[repr(C, align(4))]
struct UserCmdImage([u8; 52]);
const _: () = assert!(core::mem::size_of::<csrs_abi::pm::UserCmd>() == 52 && core::mem::align_of::<csrs_abi::pm::UserCmd>() <= 4);

/// `usercmd_t`'s 52 bytes in the i386 layout (`csrs_abi::pm::UserCmd`), padding zero, as C's designated initializer
/// leaves it (`pfnRunPlayerMove`, `sv_game.c:3812-3821`) and the spy records it. Written from the fields: Rust gives
/// padding no value to read.
fn usercmd_bytes(c: &csrs_abi::pm::UserCmd) -> [u8; 52] {
    let mut b = [0u8; 52];
    b[0..2].copy_from_slice(&c.lerp_msec.to_le_bytes());
    b[2] = c.msec;
    for (k, v) in c.viewangles.iter().enumerate() {
        b[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    b[16..20].copy_from_slice(&c.forwardmove.to_le_bytes());
    b[20..24].copy_from_slice(&c.sidemove.to_le_bytes());
    b[24..28].copy_from_slice(&c.upmove.to_le_bytes());
    b[28] = c.lightlevel;
    b[30..32].copy_from_slice(&c.buttons.to_le_bytes());
    b[32] = c.impulse;
    b[33] = c.weaponselect;
    b[36..40].copy_from_slice(&c.impact_index.to_le_bytes());
    for (k, v) in c.impact_position.iter().enumerate() {
        b[40 + 4 * k..44 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// `pfnAllowLagCompensation()` (`sv_pmove.c:143`), its answer recorded as the reference log records it. A library
/// without the function answers no (C would call through null: ReGameDLL has it).
pub(crate) fn ev_allow_lag_compensation(dll: &DllFunctions, cx: &mut AnyCx<'_>) -> bool {
    let Some(f) = dll.pfnAllowLagCompensation else { return false };
    // SAFETY: the game's function, no arguments.
    let r = call_in(cx, "dll.AllowLagCompensation", None, None, || unsafe { f() });
    report::set_fact(report::last_exited(), "r.r", r.to_string());
    r != 0
}

/// `pfnCmdEnd(cl->edict)`.
pub(crate) fn ev_cmd_end(dll: &DllFunctions, cx: &mut AnyCx<'_>, c: ClientId) {
    let (Some(f), Some(e)) = (dll.pfnCmdEnd, cx.client_entity(c)) else { return };
    let p = ed(e);
    if !p.is_null() {
        // SAFETY: the game's function on a live record.
        call_in(cx, "dll.CmdEnd", tag(e), None, || unsafe { f(p) });
    }
}

/// `pfnClientUserInfoChanged(cl->edict, cl->userinfo)` (`sv_client.c:1853`): the adapter's copy of the client's
/// userinfo is replaced first, so the buffer the game gets (and later finds with `GetInfoKeyBuffer`) is current.
pub(crate) fn ev_userinfo_changed(dll: &DllFunctions, cx: &mut AnyCx<'_>, c: ClientId, info: &str) {
    let Some(buf) = adapter::with(|a| a.client_info.get(usize::from(c.0)).map(|b| {
        b.replace(info);
        b.ptr()
    }))
    .flatten() else {
        return;
    };
    let (Some(f), Some(e)) = (dll.pfnClientUserInfoChanged, cx.client_entity(c)) else { return };
    let p = ed(e);
    if !p.is_null() {
        // SAFETY: the game's function on a live record and the adapter's userinfo buffer for this client.
        call_in(cx, "dll.ClientUserInfoChanged", tag(e), None, || unsafe { f(p, buf) });
        if report::logging() {
            report::set_fact(report::last_exited(), "a.info", info.to_owned());
        }
    }
}

/// A console line for the game (S4 task 9): the command the game registered under the line's first token (names
/// compared without case, as `BaseCmd_FindAll` does), called with the line tokenized for `Cmd_Argc`/`Cmd_Argv`/
/// `Cmd_Args` (`Cmd_TokenizeString`); `false` when the game has no such command, or registered it without a
/// function (C then tries the cvars).
pub(crate) fn ev_server_command(cx: &mut AnyCx<'_>, line: &str) -> bool {
    let (argv, args) = csrs_signon::cmd::tokenize_with_args(line.as_bytes());
    let Some(first) = argv.first() else { return false };
    let name = String::from_utf8_lossy(first).into_owned();
    let found = adapter::with(|a| a.commands.iter().find(|(k, _)| k.eq_ignore_ascii_case(&name)).and_then(|(_, f)| *f)).flatten();
    let Some(f) = found else { return false };
    adapter::with(|a| {
        a.cmd_argv = argv.iter().map(|t| CText::from_bytes(t)).collect();
        a.cmd_args = args.map(|i| CText::from_bytes(&line.as_bytes()[i..])).or_else(|| Some(CText::new("")));
    });
    // Unlogged: the C engine calls the function directly, which the reference log (the spy, between the engine and
    // the game's tables) cannot see; what the command calls is logged at the depth the reference shows it.
    report::trace(&format!("console: {}", line.trim_end()));
    prepare(&*cx);
    // SAFETY: the game's own command function, registered with `AddServerCommand`; it reads its arguments back.
    active::with_active(cx, || unsafe { f() });
    report::reraise_if_poisoned();
    true
}

/// `PM_Move` (`SV_RunCmd`, `sv_pmove.c:956`): the command's state into the adapter's `playermove_t` and the
/// engine's `movevars_t` (as `SV_SetupPMove` fills `svgame.pmove`), the game's own movement code with its callbacks
/// answered by the engine's movement world ([`crate::pmove`]), then the state back. A query the world could not
/// answer, or a callback fault, is reported and the state left as it came in (as a native game's refused move).
pub(crate) fn ev_player_move(f: Option<unsafe extern "C" fn(*mut csrs_abi::pm::PlayerMove, c_int)>, cx: &mut AnyCx<'_>, c: ClientId, mv: &mut PlayerMoveState, mover: &RefCell<Option<csrs_pmove_world::PlayerMover>>) {
    let Some(f) = f else { return };
    prepare(&*cx);
    let Some((pm, mvars)) = adapter::with(|a| (a.pmove.as_ptr(), a.pm_movevars.as_ptr())) else { return };
    // SAFETY: the adapter's own structs, from their raw allocations; C does not run. The `&mut` ends here.
    let written = unsafe {
        *mvars = csrs_pmove_world::c_movevars(&mv.movevars);
        (*pm).movevars = mvars;
        csrs_pmove_world::write_state(&mut *pm, mv)
    };
    if let Err(e) = written {
        report::note(format!("PM_Move for client {}: the state does not fit playermove_t ({e:?}); not run", c.0));
        return;
    }
    report::enter("dll.PM_Move", cx.client_entity(c).and_then(tag), None);
    if report::logging() {
        report::fact("t", report::num(cx.time() as f32));
        report::fact("a.server", "1".to_owned());
        report::fact("a.player", mv.player_index.to_string());
    }
    let compare = adapter::with(|a| a.config.compare_movement).unwrap_or(false);
    let world = cx.move_world();
    let base_sounds = world.sounds.len();
    // The port first, on copies: the state, the generator and a sound list of its own.
    let port = compare.then(|| {
        let mut rng = world.rng.clone();
        let mut sounds = Vec::new();
        let mut st = mv.clone();
        let w = csrs_game::MoveWorld {
            map: world.map,
            studio: world.studio,
            bones: world.bones,
            features: world.features,
            rng: &mut rng,
            real_time: world.real_time,
            sounds: &mut sounds,
            materials: world.materials,
        };
        let r = mover.borrow_mut().get_or_insert_with(Default::default).run(&mut st, w);
        (r, st, rng, sounds)
    });
    // SAFETY (the closure's `&*pm`): a shared borrow to read the entity lists, ended before C runs.
    let r = csrs_pmove_world::with_world(
        || unsafe { &*pm },
        mv,
        world,
        // SAFETY: the game's movement function on the adapter's `playermove_t` (it keeps the pointer from
        // `PM_Init`); `server` is 1. The context is borrowed by the world, so nothing is lent: the movement code's
        // one engine call reads only the edict block (module comment of `crate::pmove`).
        |w| crate::pmove::with_world(w, || active::nothing_lent(|| unsafe { f(pm, 1) })),
    );
    report::exit();
    report::reraise_if_poisoned();
    match r {
        Ok(((), None)) => {
            // SAFETY: the adapter's own struct; C has returned. The borrow ends here.
            if let Err(e) = csrs_pmove_world::read_state(unsafe { &*pm }, mv) {
                report::note(format!("PM_Move for client {}: the result does not fit the engine's state ({e:?})", c.0));
                return;
            }
            let diffs = port.map(|(r, st, rng, sounds)| {
                let w = cx.move_world();
                movement_differences(c, r.err().map(|e| format!("{e:?}")), &st, mv, &rng, w.rng, &sounds, &w.sounds[base_sounds.min(w.sounds.len())..])
            });
            report::movement(diffs);
        }
        Ok(((), Some(fault))) => report::note(format!("PM_Move for client {}: {fault}; the move is not applied", c.0)),
        Err(e) => report::note(format!("PM_Move for client {}: the movement world refused a query ({e:?}); the move is not applied", c.0)),
    }
}


/// Where the Rust port's movement differs from the game library's for one command: a refused port run, the state
/// field by field (by their `Debug` text, so `-0.0` and `0.0` differ, as the bits do), the generator afterwards (the
/// same draws), and the sounds started.
#[allow(clippy::too_many_arguments)]
fn movement_differences(
    c: ClientId,
    port_error: Option<String>,
    port: &PlayerMoveState,
    game: &PlayerMoveState,
    port_rng: &csrs_game::XashRng,
    game_rng: &csrs_game::XashRng,
    port_sounds: &[csrs_game::MoveSound],
    game_sounds: &[csrs_game::MoveSound],
) -> Vec<String> {
    let mut d = Vec::new();
    if let Some(e) = port_error {
        d.push(format!("client {}: the port refused the move ({e})", c.0));
        return d;
    }
    let (a, b) = (format!("{port:?}"), format!("{game:?}"));
    if a != b {
        // The first differing `field: value` of the two `Debug` texts.
        let fields = |s: &str| s.split(", ").map(str::to_owned).collect::<Vec<_>>();
        let (fa, fb) = (fields(&a), fields(&b));
        if let Some((x, y)) = fa.iter().zip(&fb).find(|(x, y)| x != y) {
            d.push(format!("client {}: port {x} / library {y}", c.0));
        } else {
            d.push(format!("client {}: the states differ in length", c.0));
        }
    }
    if port_rng != game_rng {
        d.push(format!("client {}: different random draws", c.0));
    }
    if port_sounds != game_sounds {
        d.push(format!("client {}: sounds port {port_sounds:?} / library {game_sounds:?}", c.0));
    }
    d
}
