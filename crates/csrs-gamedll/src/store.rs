// SPDX-License-Identifier: GPL-3.0-or-later
//! [`CEdictStore`]: the engine's entity store as C memory. `max_edicts` `edict_t`s in one fixed block (i386 layout
//! from `csrs-abi`), never moved, because ReGameDLL keeps pointers into it; the engine reads and writes the same
//! records through the [`Record`] accessors of [`CEdict`], which translate edict pointers and `string_t` offsets
//! (`docs/game-interface.md`, sections 11, 18.2 and 20).
//!
//! The memory belongs to a [`CHeap`] the store shares with the game hosted on it (rule 7, review C1). The store
//! holds the string pool (decision D24, accepted with modifications): a `StrId` is the `string_t` itself. A store
//! holds data only and never calls game code (review M7): the game's `OnFreeEntPrivateData` and `SetAbsBox` run
//! through the engine's legacy hooks ([`crate::CGame::legacy_hooks`]).

use core::cell::UnsafeCell;
use core::ptr;
use std::borrow::Cow;
use std::rc::Rc;

use csrs_abi::types::{Edict, EntVars, StringT};
use csrs_game::{AbsBoxRule, EntFlags, EntityId, EntityStore, ModelIndex, MoveType, Record, Solid, StrId, StringStore, Vec3};

pub use crate::heap::StoreError;
use crate::cmem::until_nul;
use crate::heap::CHeap;
use crate::region::{self, Side};
use crate::report;

/// One slot's record: the `entvars_t` of its `edict_t` (`v`), and nothing else. `#[repr(transparent)]`, so a pointer
/// to it is the `entvars_t *` C sees; an [`UnsafeCell`], so a shared reference to it never claims that C cannot
/// write it (rule 3).
///
/// **Only `entvars_t` (review C2).** A `&mut CEdict` never covers the record's `free`, `serialnumber` or
/// `pvPrivateData` words, which the region reads and the slot notifications write through the block's raw base. So a
/// field that names the record itself (`pev->owner = ENT(pev)`) translates without a raw read inside a live `&mut`.
#[repr(transparent)]
pub struct CEdict(UnsafeCell<EntVars>);

impl CEdict {
    fn vars(&self) -> &EntVars {
        // SAFETY: C writes records only while it runs, and the engine holds no record reference across a call that
        // reaches C (rule 3); one thread.
        unsafe { &*self.0.get() }
    }

    fn vars_mut(&mut self) -> &mut EntVars {
        self.0.get_mut()
    }

    /// The side table entry of this record's slot (address arithmetic on the record's own address, never a read
    /// through it), or null when the record is not in the thread's region.
    fn side(&self) -> *mut Side {
        let r = region::current();
        r.index_of_vars(self.0.get()).map_or(ptr::null_mut(), |i| r.side(i))
    }
}

impl core::fmt::Debug for CEdict {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let v = self.vars();
        f.debug_struct("CEdict").field("classname", &v.classname).field("origin", &v.origin).finish_non_exhaustive()
    }
}

/// A field of `entvars_t` read and written as a native record field.
trait CField<R> {
    fn read(&self) -> R;
    fn write(&mut self, v: R);
}

macro_rules! same {
    ($($t:ty),*) => {$(
        impl CField<$t> for $t {
            fn read(&self) -> $t { *self }
            fn write(&mut self, v: $t) { *self = v; }
        }
    )*};
}
same!(f32, i32, Vec3, [u8; 4], [u8; 2]);

macro_rules! int_newtype {
    ($($t:ident),*) => {$(
        impl CField<$t> for i32 {
            fn read(&self) -> $t { $t(*self) }
            fn write(&mut self, v: $t) { *self = v.0; }
        }
    )*};
}
int_newtype!(Solid, MoveType, EntFlags);

/// `string_t` is the offset itself (D24): the C store's representation of a `StrId`.
impl CField<StrId> for StringT {
    fn read(&self) -> StrId {
        StrId::from_bits(*self as u32)
    }
    fn write(&mut self, v: StrId) {
        *self = v.to_bits() as StringT;
    }
}

/// `modelindex` is an `int` in C; a value the typed index cannot hold reads as no model.
impl CField<ModelIndex> for i32 {
    fn read(&self) -> ModelIndex {
        u16::try_from(*self).map_or(ModelIndex::NONE, ModelIndex)
    }
    fn write(&mut self, v: ModelIndex) {
        *self = i32::from(v.0);
    }
}

/// Edict pointers, through the thread's [`Region`].
impl CField<Option<EntityId>> for *mut Edict {
    fn read(&self) -> Option<EntityId> {
        region::current().id_of(*self)
    }
    fn write(&mut self, v: Option<EntityId>) {
        *self = region::current().ptr_for(v);
    }
}

macro_rules! record {
    ($( $get:ident / $set:ident : $ty:ty = $field:ident ),* $(,)?) => {
        impl Record for CEdict {
            $(
                fn $get(&self) -> $ty {
                    CField::<$ty>::read(&self.vars().$field)
                }
                fn $set(&mut self, v: $ty) {
                    CField::<$ty>::write(&mut self.vars_mut().$field, v)
                }
            )*

            fn iuser(&self) -> [i32; 4] {
                let v = self.vars();
                [v.iuser1, v.iuser2, v.iuser3, v.iuser4]
            }
            fn set_iuser(&mut self, a: [i32; 4]) {
                let v = self.vars_mut();
                [v.iuser1, v.iuser2, v.iuser3, v.iuser4] = a;
            }
            fn fuser(&self) -> [f32; 4] {
                let v = self.vars();
                [v.fuser1, v.fuser2, v.fuser3, v.fuser4]
            }
            fn set_fuser(&mut self, a: [f32; 4]) {
                let v = self.vars_mut();
                [v.fuser1, v.fuser2, v.fuser3, v.fuser4] = a;
            }
            fn vuser(&self) -> [Vec3; 4] {
                let v = self.vars();
                [v.vuser1, v.vuser2, v.vuser3, v.vuser4]
            }
            fn set_vuser(&mut self, a: [Vec3; 4]) {
                let v = self.vars_mut();
                [v.vuser1, v.vuser2, v.vuser3, v.vuser4] = a;
            }

            /// From the side table (review M5): a native class's rule, else `Standard`. A slot whose rule a native
            /// class set is skipped by the C game's `SetAbsBox` hook, so the engine applies the rule.
            fn abs_box_rule(&self) -> AbsBoxRule {
                let s = self.side();
                // SAFETY: inside the side table, which lives while the region is installed; no reference covers it.
                if s.is_null() { AbsBoxRule::Standard } else { unsafe { (*s).rule } }
            }
            fn set_abs_box_rule(&mut self, v: AbsBoxRule) {
                let s = self.side();
                if !s.is_null() {
                    // SAFETY: as above.
                    unsafe { *s = Side { rule: v, native: true } };
                }
            }

            /// `SV_InitEdict`'s part on the record (`sv_game.c:969-982`): `entvars_t` zeroed, `pContainingEntity`
            /// pointing back at the record, the four controllers at 0x7F; the side table entry cleared. `free`,
            /// `serialnumber` and the private data are the slot notifications' and the legacy hooks'.
            fn reset(&mut self) {
                let r = region::current();
                // The back pointer comes from the block's raw base, never from `self` (rule 1).
                let me = r.index_of_vars(self.0.get()).map_or(ptr::null_mut(), |i| r.ptr(i));
                let s = self.side();
                if !s.is_null() {
                    // SAFETY: inside the side table; no reference covers it.
                    unsafe { *s = Side::default() };
                }
                let v = self.vars_mut();
                // SAFETY: every field of `entvars_t` is an integer, a float or a raw pointer: all zero is valid.
                *v = unsafe { core::mem::zeroed::<EntVars>() };
                v.pContainingEntity = me;
                v.controller = [0x7F; 4];
            }
        }
    };
}

record! {
    classname / set_classname: StrId = classname,
    targetname / set_targetname: StrId = targetname,
    target / set_target: StrId = target,
    model / set_model_name: StrId = model,
    modelindex / set_modelindex: ModelIndex = modelindex,
    origin / set_origin: Vec3 = origin,
    angles / set_angles: Vec3 = angles,
    v_angle / set_v_angle: Vec3 = v_angle,
    punchangle / set_punchangle: Vec3 = punchangle,
    avelocity / set_avelocity: Vec3 = avelocity,
    velocity / set_velocity: Vec3 = velocity,
    basevelocity / set_basevelocity: Vec3 = basevelocity,
    clbasevelocity / set_clbasevelocity: Vec3 = clbasevelocity,
    movedir / set_movedir: Vec3 = movedir,
    view_ofs / set_view_ofs: Vec3 = view_ofs,
    mins / set_mins: Vec3 = mins,
    maxs / set_maxs: Vec3 = maxs,
    size / set_size_vec: Vec3 = size,
    absmin / set_absmin: Vec3 = absmin,
    absmax / set_absmax: Vec3 = absmax,
    solid / set_solid: Solid = solid,
    movetype / set_movetype: MoveType = movetype,
    flags / set_flags: EntFlags = flags,
    effects / set_effects: i32 = effects,
    skin / set_skin: i32 = skin,
    rendermode / set_rendermode: i32 = rendermode,
    spawnflags / set_spawnflags: i32 = spawnflags,
    waterlevel / set_waterlevel: i32 = waterlevel,
    watertype / set_watertype: i32 = watertype,
    deadflag / set_deadflag: i32 = deadflag,
    team / set_team: i32 = team,
    playerclass / set_playerclass: i32 = playerclass,
    groupinfo / set_groupinfo: i32 = groupinfo,
    button / set_button: i32 = button,
    impulse / set_impulse: i32 = impulse,
    oldbuttons / set_oldbuttons: i32 = oldbuttons,
    fixangle / set_fixangle: i32 = fixangle,
    light_level / set_light_level: i32 = light_level,
    in_duck / set_in_duck: i32 = bInDuck,
    time_step_sound / set_time_step_sound: i32 = flTimeStepSound,
    swim_time / set_swim_time: i32 = flSwimTime,
    duck_time / set_duck_time: i32 = flDuckTime,
    step_left / set_step_left: i32 = iStepLeft,
    fall_velocity / set_fall_velocity: f32 = flFallVelocity,
    gravity / set_gravity: f32 = gravity,
    friction / set_friction: f32 = friction,
    ltime / set_ltime: f32 = ltime,
    nextthink / set_nextthink: f32 = nextthink,
    speed / set_speed: f32 = speed,
    dmg / set_dmg: f32 = dmg,
    health / set_health: f32 = health,
    takedamage / set_takedamage: f32 = takedamage,
    maxspeed / set_maxspeed: f32 = maxspeed,
    teleport_time / set_teleport_time: f32 = teleport_time,
    animtime / set_animtime: f32 = animtime,
    oldorigin / set_oldorigin: Vec3 = oldorigin,
    air_finished / set_air_finished: f32 = air_finished,
    pain_finished / set_pain_finished: f32 = pain_finished,
    dmgtime / set_dmgtime: f32 = dmgtime,
    radsuit_finished / set_radsuit_finished: f32 = radsuit_finished,
    owner / set_owner: Option<EntityId> = owner,
    groundentity / set_groundentity: Option<EntityId> = groundentity,
    aiment / set_aiment: Option<EntityId> = aiment,
    frame / set_frame: f32 = frame,
    sequence / set_sequence: i32 = sequence,
    controller / set_controller: [u8; 4] = controller,
    blending / set_blending: [u8; 2] = blending,
    gamestate / set_gamestate: i32 = gamestate,
    netname / set_netname: StrId = netname,
    message / set_message: StrId = message,
    colormap / set_colormap: i32 = colormap,
    renderamt / set_renderamt: f32 = renderamt,
    rendercolor / set_rendercolor: Vec3 = rendercolor,
    renderfx / set_renderfx: i32 = renderfx,
    scale / set_scale: f32 = scale,
    framerate / set_framerate: f32 = framerate,
    body / set_body: i32 = body,
    gaitsequence / set_gaitsequence: i32 = gaitsequence,
    viewmodel / set_viewmodel: StrId = viewmodel,
    weaponmodel / set_weaponmodel: StrId = weaponmodel,
    weapons / set_weapons: i32 = weapons,
    fov / set_fov: f32 = fov,
    weaponanim / set_weaponanim: i32 = weaponanim,
    pushmsec / set_pushmsec: i32 = pushmsec,
    max_health / set_max_health: f32 = max_health,
    armorvalue / set_armorvalue: f32 = armorvalue,
    startpos / set_startpos: Vec3 = startpos,
    endpos / set_endpos: Vec3 = endpos,
    impacttime / set_impacttime: f32 = impacttime,
    starttime / set_starttime: f32 = starttime,
}

/// The C store: a handle on the jointly owned [`CHeap`]. Dropping it frees the memory only when no game holds it
/// any more, and never under a real library (rule 7).
///
/// The review's probes P5 and P6 (`docs/s4-task6b-independent-review.md`, appendix A) were undefined behaviour from
/// safe code; they no longer compile (review H1). P5, a region kept past its store:
/// ```compile_fail
/// let store = csrs_gamedll::CEdictStore::new(8, 256).unwrap();
/// let r = store.region();
/// ```
/// P6, an arbitrary span declared readable:
/// ```compile_fail
/// let store = csrs_gamedll::CEdictStore::new(8, 256).unwrap();
/// store.memory().add_readable(core::ptr::null(), 16);
/// ```
/// And a game library whose promises the adapter relies on is an `unsafe trait` to implement:
/// ```compile_fail
/// struct L;
/// impl csrs_gamedll::GameLibrary for L {
///     unsafe fn give_fnptrs(&self, _: *mut csrs_abi::tables::EngineFuncs, _: *mut csrs_abi::types::GlobalVars) -> bool { true }
///     unsafe fn new_dll_functions(&self, _: *mut csrs_abi::tables::NewDllFunctions) -> bool { true }
///     unsafe fn entity_api(&self, _: *mut csrs_abi::tables::DllFunctions) -> bool { true }
///     fn class(&self, _: &core::ffi::CStr) -> Option<csrs_gamedll::ClassFn> { None }
///     fn readable_spans(&self) -> Vec<(*const u8, usize)> { Vec::new() }
///     fn describe(&self) -> String { String::new() }
/// }
/// ```
pub struct CEdictStore {
    heap: Rc<CHeap>,
    len: usize,
}

impl core::fmt::Debug for CEdictStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CEdictStore").field("capacity", &self.heap.capacity()).field("len", &self.len).field("strings", &self.arena_usage()).finish_non_exhaustive()
    }
}

impl CEdictStore {
    /// `max_edicts` cleared records (at most [`crate::MAX_EDICTS`]) and a string arena whose first block has
    /// `string_capacity` bytes. Installs the block as this thread's region; fails while another C store's memory
    /// lives on this thread.
    pub fn new(max_edicts: usize, string_capacity: usize) -> Result<CEdictStore, StoreError> {
        Ok(CEdictStore { heap: CHeap::new(max_edicts, string_capacity)?, len: 0 })
    }

    /// Bytes of the arena in use, and allocated, over all its blocks.
    pub fn arena_usage(&self) -> (usize, usize) {
        self.heap.arena.borrow().usage()
    }

    /// The arena's blocks (block 0 plus those it grew by).
    pub fn arena_blocks(&self) -> usize {
        self.heap.arena.borrow().blocks()
    }

    /// Files lent to the game (`LoadFileForMe`) and not yet returned.
    pub fn lent_files(&self) -> usize {
        self.heap.mem.file_count()
    }

    /// Private data blocks still allocated.
    pub fn private_blocks(&self) -> usize {
        self.heap.mem.private_count()
    }

    /// The slot of an `edict_t *` (for example one the game library kept), by address only, never read through:
    /// `None` for null or a pointer that is not a record of this store's block.
    pub fn slot_of(&self, p: *const Edict) -> Option<usize> {
        self.heap.region().index_of(p)
    }

    /// Whether slot `i` is in use (`SV_IsValidEdict`).
    pub fn slot_in_use(&self, i: usize) -> bool {
        self.heap.region().is_valid(i)
    }

    pub(crate) fn heap(&self) -> &Rc<CHeap> {
        &self.heap
    }

    fn edict(&self, i: usize) -> *mut Edict {
        self.heap.region().ptr(i)
    }

    /// The bytes of a `string_t` (section 20.5): in the arena; else (`MAKE_STRING` of memory the game owns) in memory
    /// the adapter knows; else, on the real target only, copied with a read that cannot fault; else reported and
    /// empty (fail closed).
    fn resolve(&self, id: StrId) -> Cow<'_, [u8]> {
        let off = id.to_bits() as i32;
        let (found, base) = {
            let a = self.heap.arena.borrow();
            (a.at(off), a.base())
        };
        let span = found.or_else(|| {
            // `pStringBase + offset`, with 32-bit wrap-around as in C; the pointer keeps the provenance of the region
            // found, never an integer's.
            let addr = (base as usize).wrapping_add(off as isize as usize);
            self.heap.mem.readable(addr)
        });
        if let Some((p, len)) = span {
            // SAFETY: `len` bytes from `p` lie inside one block the heap owns, which lives as long as `self`. Their
            // contents change only through `&mut self` (an allocation, a clear) or while C runs, which needs the
            // engine's `&mut` borrow; neither can happen while this `&self` borrow lives (rule 3).
            return Cow::Borrowed(until_nul(unsafe { core::slice::from_raw_parts(p, len) }));
        }
        let addr = (base as usize).wrapping_add(off as isize as usize);
        match crate::foreign::c_string(addr) {
            Some(bytes) => {
                report::foreign_string();
                Cow::Owned(bytes)
            }
            None => {
                report::unresolved_string(off);
                Cow::Borrowed(&[])
            }
        }
    }
}

impl StringStore for CEdictStore {
    /// `SV_AllocString` into the arena. A refused allocation **stops the server** (D24, modification 1): it is
    /// reported and panics, which the trampoline's guard turns into a poisoned adapter and a re-raise once C has
    /// returned; it never hands C a 0 as if nothing happened.
    fn alloc_bytes(&mut self, s: &[u8]) -> StrId {
        let r = self.heap.arena.borrow_mut().alloc(s);
        match r {
            Some(off) => StrId::from_bits(off),
            None => {
                report::arena_refused(s.len());
                panic!("string arena: ALLOC_STRING of {} bytes refused (no block can take it); the server stops", s.len());
            }
        }
    }
    fn string_bytes(&self, s: StrId) -> Cow<'_, [u8]> {
        self.resolve(s)
    }
    /// As the trait's, and text that is not UTF-8 is counted (it is kept losslessly in [`Self::string_bytes`]).
    fn string(&self, s: StrId) -> Cow<'_, str> {
        let b = self.resolve(s);
        if core::str::from_utf8(&b).is_err() {
            report::non_utf8_string(s.to_bits() as i32);
        }
        csrs_game::strings::lossy(b)
    }
    fn clear_strings(&mut self) {
        self.heap.arena.borrow_mut().clear();
    }
}

impl EntityStore for CEdictStore {
    type Rec = CEdict;

    fn len(&self) -> usize {
        self.len
    }
    fn capacity(&self) -> usize {
        self.heap.capacity()
    }
    fn grow_to(&mut self, n: usize) {
        let n = n.min(self.heap.capacity());
        for i in self.len..n {
            self.len = i + 1;
            if let Some(r) = self.get_mut(i) {
                r.reset();
            }
        }
        self.len = self.len.max(n);
    }
    fn get(&self, index: usize) -> Option<&CEdict> {
        // SAFETY: inside the block (index < len <= cap); the reference covers the record's `entvars_t` only, taken by
        // address from the raw base (rule 3, review C2).
        (index < self.len).then(|| unsafe { &*(ptr::addr_of_mut!((*self.edict(index)).v) as *const CEdict) })
    }
    fn get_mut(&mut self, index: usize) -> Option<&mut CEdict> {
        // SAFETY: as in `get`; `&mut self` excludes every other reference the engine could hold to a record.
        (index < self.len).then(|| unsafe { &mut *(ptr::addr_of_mut!((*self.edict(index)).v) as *mut CEdict) })
    }

    /// `SV_InitEdict`'s slot words: in use, with `serial` (data only).
    fn slot_init(&mut self, index: usize, serial: u32) {
        let p = self.edict(index);
        if !p.is_null() {
            // SAFETY: a record of the block, from its raw base; the words lie outside `entvars_t`, so no record
            // reference covers them (rule 3).
            unsafe {
                (*p).serialnumber = serial as i32;
                (*p).free = 0;
            }
        }
    }

    /// `SV_FreeEdict`'s slot words: free, with the new serial and free time (data only).
    fn slot_free(&mut self, index: usize, serial: u32, freetime: f32) {
        let p = self.edict(index);
        if !p.is_null() {
            // SAFETY: as in `slot_init`.
            unsafe {
                (*p).freetime = freetime;
                (*p).serialnumber = serial as i32;
                (*p).free = 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_translate_pointers_and_strings() {
        let mut s = CEdictStore::new(8, 256).unwrap();
        assert_eq!(CEdictStore::new(8, 256).unwrap_err(), StoreError::RegionInUse, "one per thread");
        assert_eq!(CEdictStore::new(crate::MAX_EDICTS + 1, 256).unwrap_err(), StoreError::BadCapacity(crate::MAX_EDICTS + 1));
        s.grow_to(4);
        let r = s.heap().region();
        for i in 0..4 {
            s.slot_init(i, 7);
        }
        let name = s.alloc_string("info_target");
        let e3 = EntityId::new(3, 7);
        {
            let rec = s.get_mut(1).unwrap();
            rec.set_classname(name);
            rec.set_owner(Some(e3));
            rec.set_aiment(Some(EntityId::new(3, 6)));
            rec.set_iuser([1, 2, 3, 4]);
        }
        // SAFETY: reading back what C would see; no record reference is live.
        let raw = unsafe { &(*r.ptr(1)).v };
        assert_eq!(raw.owner, r.ptr(3), "the handle became the record's address");
        assert!(raw.aiment.is_null(), "a stale handle is not written as the slot's next occupant");
        assert_eq!(raw.pContainingEntity, r.ptr(1));
        assert_eq!(raw.controller, [0x7F; 4]);
        assert_eq!(raw.iuser3, 3);
        let rec = s.get(1).unwrap();
        assert_eq!(rec.owner(), Some(e3));
        assert_eq!(s.string(rec.classname()), "info_target");
        // A free slot reads with its new serial, so an old handle to it no longer resolves.
        s.slot_free(3, 8, 1.5);
        assert_eq!(s.get(1).unwrap().owner(), Some(EntityId::new(3, 8)));
        assert!(!r.is_valid(3));
        // A `string_t` naming address 1, never mapped: unreadable on every target (on i686 the fault-free read
        // reports it; elsewhere there is no such read).
        let unmapped = StrId::from_bits(1usize.wrapping_sub(s.heap().string_base() as usize) as u32);
        assert_eq!(&*s.string_bytes(unmapped), b"", "names no readable memory");
        assert!(report::snapshot().unresolved_strings >= 1);
    }

    #[test]
    fn text_that_is_not_utf8_is_kept() {
        let mut s = CEdictStore::new(4, 256).unwrap();
        let id = s.alloc_bytes(b"Jos\xe9");
        assert_eq!(&*s.string_bytes(id), b"Jos\xe9", "lossless (review M6)");
        assert_eq!(s.string(id), "Jos\u{fffd}");
        assert_eq!(report::snapshot().non_utf8_strings, 1, "counted, not read as empty");
    }

    #[test]
    fn a_native_rule_lives_in_the_side_table() {
        let mut s = CEdictStore::new(4, 256).unwrap();
        s.grow_to(2);
        let rule = AbsBoxRule::Offsets { mins: [-1.0; 3], maxs: [1.0; 3] };
        s.get_mut(1).unwrap().set_abs_box_rule(rule);
        assert_eq!(s.get(1).unwrap().abs_box_rule(), rule);
        assert_eq!(s.get(0).unwrap().abs_box_rule(), AbsBoxRule::Standard);
        // SAFETY: the side table entry, read back with no reference live.
        assert!(unsafe { (*s.heap().region().side(1)).native });
        s.get_mut(1).unwrap().reset();
        assert_eq!(s.get(1).unwrap().abs_box_rule(), AbsBoxRule::Standard, "reset clears it");
    }

    #[test]
    fn the_memory_outlives_the_store_while_shared() {
        let s = CEdictStore::new(4, 256).unwrap();
        let heap = Rc::clone(s.heap());
        let base = heap.region().base();
        drop(s);
        assert_eq!(region::current().base(), base, "still installed while another owner holds it");
        assert_eq!(CEdictStore::new(4, 256).unwrap_err(), StoreError::RegionInUse);
        drop(heap);
        assert!(region::current().base().is_null(), "uninstalled with the last owner");
        CEdictStore::new(4, 256).unwrap();
    }
}
