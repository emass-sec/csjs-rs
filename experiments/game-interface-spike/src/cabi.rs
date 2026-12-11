// SPDX-License-Identifier: GPL-3.0-or-later
//! Configuration 2: a C-style game standing in for ReGameDLL. It holds raw pointers into C-layout records, writes
//! fields through them, keeps private data keyed by record address, and re-enters the engine through an `extern "C"`
//! table from inside its callbacks. [`CGame`] and [`CHooks`] are the adapter's part (`csrs-gamedll`'s job); all
//! `unsafe` of the spike is in this file, none in `engine.rs`.
//!
//! The pattern under test:
//! - The C store is **fixed-capacity raw memory** (`max_edicts` records, never moved), because C keeps pointers into
//!   it. Rust hands out short-lived references to one record at a time, and only while no C code runs.
//! - While the adapter calls into C, the current engine context is published as a raw pointer ([`ACTIVE`]), scoped to
//!   that call and restored after it; the engine trampolines reach the engine only through it.
//! - Hooks (calls the engine makes while it is in the middle of a service) run with [`ACTIVE`] cleared, so a C hook
//!   that tried to re-enter the engine is refused and counted, never allowed to alias the context.

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::ptr;

use crate::engine::Cx;
use crate::{default_abs_box, impl_record, EntityId, EntityStore, Game, Hooks, Vec3};

/// The C-layout record (a subset of `entvars_t`, `#[repr(C)]`). Not `Clone`.
#[repr(C)]
#[derive(Debug, Default)]
pub struct CEntVars {
    pub origin: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub absmin: Vec3,
    pub absmax: Vec3,
    pub nextthink: f32,
}
impl_record!(CEntVars);

/// Records in C memory: allocated once at full capacity, never moved, freed on drop.
pub struct CStore {
    base: *mut CEntVars,
    cap: usize,
    len: usize,
}

impl CStore {
    pub fn new(cap: usize) -> Self {
        let cells: Box<[UnsafeCell<CEntVars>]> = (0..cap).map(|_| UnsafeCell::new(CEntVars::default())).collect();
        // `UnsafeCell<T>` has `T`'s layout: the slice is `cap` C records in a row.
        let base = Box::into_raw(cells) as *mut UnsafeCell<CEntVars> as *mut CEntVars;
        CStore { base, cap, len: 0 }
    }

    /// The pointer C holds for a record (`edict_t *`).
    pub fn ptr(&self, i: u32) -> *mut CEntVars {
        assert!((i as usize) < self.len);
        // SAFETY: in bounds of the allocation.
        unsafe { self.base.add(i as usize) }
    }

    /// `IndexOfEdict`: the slot of a pointer C gave back; `None` for a pointer outside the records.
    pub fn index_of(&self, p: *const CEntVars) -> Option<u32> {
        let off = (p as usize).checked_sub(self.base as usize)?;
        let size = std::mem::size_of::<CEntVars>();
        (off % size == 0 && off / size < self.len).then_some((off / size) as u32)
    }
}

impl Drop for CStore {
    fn drop(&mut self) {
        // SAFETY: the pointer and length are those of the boxed slice made in `new`.
        unsafe {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(self.base as *mut UnsafeCell<CEntVars>, self.cap)));
        }
    }
}

impl EntityStore for CStore {
    type Rec = CEntVars;
    fn len(&self) -> usize {
        self.len
    }
    fn grow(&mut self) -> bool {
        if self.len >= self.cap {
            return false;
        }
        self.len += 1;
        true
    }
    fn rec(&self, i: u32) -> &CEntVars {
        // SAFETY: in bounds; C writes these records only while the engine has called into C, and the engine holds no
        // record reference across such a call (every engine-to-C call needs the store or the context mutably).
        unsafe { &*self.ptr(i) }
    }
    fn rec_mut(&mut self, i: u32) -> &mut CEntVars {
        // SAFETY: as for `rec`, and `&mut self` excludes other Rust references to the records.
        unsafe { &mut *self.ptr(i) }
    }
}

// ---- The "C game" (stands in for ReGameDLL: C ABI, raw pointers, re-entry) ----

/// The engine table the game receives (`enginefuncs_t`, five slots).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EngFuncs {
    pub set_origin: unsafe extern "C" fn(*mut CEntVars, *const f32),
    pub set_size: unsafe extern "C" fn(*mut CEntVars, *const f32, *const f32),
    pub remove_entity: unsafe extern "C" fn(*mut CEntVars),
    pub create_entity: unsafe extern "C" fn() -> *mut CEntVars,
    pub time: unsafe extern "C" fn() -> f32,
}

/// The game table the engine receives (`DLL_FUNCTIONS` and `NEW_DLL_FUNCTIONS`, four slots).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GameFuncs {
    pub spawn: unsafe extern "C" fn(*mut CEntVars),
    pub think: unsafe extern "C" fn(*mut CEntVars),
    pub set_abs_box: unsafe extern "C" fn(*mut CEntVars),
    pub on_free: unsafe extern "C" fn(*mut CEntVars),
}

pub mod fake_c_game {
    //! Written as C would be: globals, raw pointers, fields written in place.
    use super::*;

    thread_local! {
        static ENG: Cell<Option<EngFuncs>> = const { Cell::new(None) };
        /// `pvPrivateData`, keyed by record address.
        static PRIVATE: RefCell<HashMap<usize, u32>> = RefCell::new(HashMap::new());
        pub static LIFE: Cell<u32> = const { Cell::new(3) };
        /// Set to make `set_abs_box` call the engine (forbidden; the adapter must refuse it).
        pub static MISBEHAVE: Cell<bool> = const { Cell::new(false) };
    }

    /// `GiveFnptrsToDll` and `GetEntityAPI2` in one.
    pub fn exchange(eng: EngFuncs) -> GameFuncs {
        ENG.set(Some(eng));
        PRIVATE.with_borrow_mut(HashMap::clear);
        GameFuncs { spawn, think, set_abs_box, on_free }
    }

    fn eng() -> EngFuncs {
        ENG.get().expect("engine table not given")
    }

    unsafe extern "C" fn spawn(pev: *mut CEntVars) {
        (eng().set_size)(pev, [-16.0f32; 3].as_ptr(), [16.0f32; 3].as_ptr());
        (*pev).nextthink = (eng().time)() + 0.1;
        PRIVATE.with_borrow_mut(|m| m.insert(pev as usize, 0));
    }

    unsafe extern "C" fn think(pev: *mut CEntVars) {
        // The borrow of PRIVATE ends before any engine call: the engine calls `on_free` back into this game.
        let Some(n) = PRIVATE.with_borrow_mut(|m| m.get_mut(&(pev as usize)).map(|n| {
            *n += 1;
            *n
        })) else {
            return;
        };
        let o = (*pev).origin;
        let moved = [o[0] + 10.0, o[1], o[2]];
        (eng().set_origin)(pev, moved.as_ptr());
        if n >= LIFE.get() {
            let child = (eng().create_entity)();
            if !child.is_null() {
                (eng().set_size)(child, [-1.0f32; 3].as_ptr(), [1.0f32; 3].as_ptr());
                PRIVATE.with_borrow_mut(|m| m.insert(child as usize, 0));
            }
            (eng().remove_entity)(pev);
        } else {
            (*pev).nextthink = (eng().time)() + 0.1;
        }
    }

    unsafe extern "C" fn set_abs_box(pev: *mut CEntVars) {
        let (lo, hi) = default_abs_box((*pev).origin, (*pev).mins, (*pev).maxs);
        (*pev).absmin = lo;
        (*pev).absmax = hi;
        if MISBEHAVE.get() {
            (eng().set_origin)(pev, [0.0; 3].as_ptr());
        }
    }

    unsafe extern "C" fn on_free(pev: *mut CEntVars) {
        PRIVATE.with_borrow_mut(|m| m.remove(&(pev as usize)));
    }

    pub fn private_count() -> usize {
        PRIVATE.with_borrow(HashMap::len)
    }
}

// ---- The adapter ----

type CCx = Cx<'static, CStore, CHooks>;

thread_local! {
    /// The engine context of the adapter call in progress; null outside C calls and during hooks.
    static ACTIVE: Cell<*mut CCx> = const { Cell::new(ptr::null_mut()) };
    /// Engine calls refused because they came from a hook (or from outside any call).
    pub static REFUSED: Cell<u32> = const { Cell::new(0) };
    /// The store's records, for pointer conversion in the trampolines without touching the context.
    static STORE: Cell<*const CStore> = const { Cell::new(ptr::null()) };
}

/// Runs `f` (a call into C) with `cx` published for the trampolines, then restores the previous one (nesting).
fn with_active<R>(cx: &mut Cx<'_, CStore, CHooks>, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE.replace(cx as *mut Cx<'_, CStore, CHooks> as *mut CCx);
    let r = f();
    ACTIVE.set(prev);
    r
}

/// The context for a trampoline, or `None` (counted) when C called the engine where it may not.
///
/// # Safety
/// Only from a trampoline, while the adapter call that published the context is on the stack.
unsafe fn active<'a>() -> Option<&'a mut CCx> {
    let p = ACTIVE.get();
    if p.is_null() {
        REFUSED.set(REFUSED.get() + 1);
        return None;
    }
    // SAFETY: published by `with_active` from a live `&mut Cx` that is not used until the C call returns, and
    // cleared while hooks run, so this is the only reference in use.
    Some(&mut *p)
}

fn index_of(p: *const CEntVars) -> Option<u32> {
    let s = STORE.get();
    // SAFETY: STORE is set by `CGame::new` to the server's store, which outlives every C call in the spike.
    (!s.is_null()).then(|| unsafe { (*s).index_of(p) }).flatten()
}

unsafe extern "C" fn eng_set_origin(pev: *mut CEntVars, v: *const f32) {
    let Some(cx) = active() else { return };
    let Some(i) = index_of(pev) else { return };
    let Some(id) = cx.id(i) else { return };
    cx.set_origin(id, [*v, *v.add(1), *v.add(2)]);
}

unsafe extern "C" fn eng_set_size(pev: *mut CEntVars, mins: *const f32, maxs: *const f32) {
    let Some(cx) = active() else { return };
    let Some(i) = index_of(pev) else { return };
    let Some(id) = cx.id(i) else { return };
    let v = |p: *const f32| [*p, *p.add(1), *p.add(2)];
    cx.set_size(id, v(mins), v(maxs));
}

unsafe extern "C" fn eng_remove_entity(pev: *mut CEntVars) {
    let Some(cx) = active() else { return };
    let Some(i) = index_of(pev) else { return };
    if let Some(id) = cx.id(i) {
        cx.remove(id);
    }
}

unsafe extern "C" fn eng_create_entity() -> *mut CEntVars {
    let Some(cx) = active() else { return ptr::null_mut() };
    match cx.create() {
        Some(id) => (*STORE.get()).ptr(id.index),
        None => ptr::null_mut(),
    }
}

unsafe extern "C" fn eng_time() -> f32 {
    active().map_or(0.0, |cx| cx.time as f32)
}

/// The hooks over C: the game table's re-entrant slots, called with the context withdrawn.
pub struct CHooks {
    pub game: GameFuncs,
}

impl CHooks {
    fn hook(&self, f: unsafe extern "C" fn(*mut CEntVars), store: &mut CStore, i: u32) {
        let pev = store.ptr(i);
        let prev = ACTIVE.replace(ptr::null_mut());
        // SAFETY: `pev` points at a live record; no Rust reference to it is held during the call.
        unsafe { f(pev) };
        ACTIVE.set(prev);
    }
}

impl Hooks<CStore> for CHooks {
    fn abs_box(&self, store: &mut CStore, i: u32) {
        self.hook(self.game.set_abs_box, store, i);
    }
    fn on_free(&self, store: &mut CStore, i: u32) {
        self.hook(self.game.on_free, store, i);
    }
}

/// The engine-to-game calls over C.
pub struct CGame {
    pub game: GameFuncs,
}

impl CGame {
    /// Exchanges the tables and returns the game with its hooks. `store` must be the server's store and stay where it
    /// is (the spike boxes the server).
    pub fn new(store: &CStore) -> (CGame, CHooks) {
        STORE.set(store as *const CStore);
        REFUSED.set(0);
        let eng = EngFuncs {
            set_origin: eng_set_origin,
            set_size: eng_set_size,
            remove_entity: eng_remove_entity,
            create_entity: eng_create_entity,
            time: eng_time,
        };
        let game = fake_c_game::exchange(eng);
        (CGame { game }, CHooks { game })
    }
}

impl Game<CStore, CHooks> for CGame {
    fn spawn(&mut self, cx: &mut Cx<'_, CStore, CHooks>, e: EntityId) {
        let pev = cx_ptr(cx, e);
        // SAFETY: a live record; the context is published for the call's re-entry.
        with_active(cx, || unsafe { (self.game.spawn)(pev) });
    }
    fn think(&mut self, cx: &mut Cx<'_, CStore, CHooks>, e: EntityId) {
        let pev = cx_ptr(cx, e);
        // SAFETY: as in `spawn`.
        with_active(cx, || unsafe { (self.game.think)(pev) });
    }
}

fn cx_ptr(cx: &Cx<'_, CStore, CHooks>, e: EntityId) -> *mut CEntVars {
    let i = cx.resolve(e).expect("live entity");
    // SAFETY: STORE is the server's store (see `index_of`).
    unsafe { (*STORE.get()).ptr(i) }
}
