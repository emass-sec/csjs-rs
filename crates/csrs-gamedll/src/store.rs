// SPDX-License-Identifier: GPL-3.0-or-later
//! [`CEdictStore`]: the engine's entity store as C memory. `max_edicts` `edict_t`s in one fixed block (i386 layout
//! from `csrs-abi`), never moved, because ReGameDLL keeps pointers into it for the whole map; the engine reads and
//! writes the same records through the [`Record`] accessors of [`CEdict`], which translate edict pointers and
//! `string_t` offsets (`docs/game-interface.md`, sections 11 and 18.2).
//!
//! The store also owns the string arena (`pStringBase`), so the engine's `StrId` is ReGameDLL's `string_t`
//! (decision D24), and the slot hooks: the C engine runs the game's `OnFreeEntPrivateData` inside `SV_FreeEdict` and
//! its `SetAbsBox` inside `SV_LinkEdict`, nested in the engine's own work; [`CEdictStore`] does the same, with the
//! context withdrawn (rule 4).

use core::cell::{Cell, UnsafeCell};
use core::ffi::c_char;
use core::ptr::{self, NonNull};
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::rc::Rc;

use csrs_abi::types::{Edict, EntVars, StringT};
use csrs_game::{AbsBoxRule, EntFlags, EntityId, EntityStore, ModelIndex, MoveType, Record, Solid, StrId, Vec3};

use crate::active;
use crate::cmem::{until_nul, Arena, CMemory};
use crate::region::{self, Region};
use crate::report;

/// One slot's `edict_t`. `#[repr(transparent)]`, so a pointer to it is the `edict_t *` C sees; an [`UnsafeCell`],
/// so a shared reference to it never claims that C cannot write it (rule 3).
#[repr(transparent)]
pub struct CEdict(UnsafeCell<Edict>);

impl CEdict {
    fn vars(&self) -> &EntVars {
        // SAFETY: C writes records only while it runs, and the engine holds no record reference across a call that
        // reaches C (rule 3); one thread.
        unsafe { &(*self.0.get()).v }
    }

    fn vars_mut(&mut self) -> &mut EntVars {
        &mut self.0.get_mut().v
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

/// `string_t` is the offset itself (D24).
impl CField<StrId> for StringT {
    fn read(&self) -> StrId {
        StrId(*self as u32)
    }
    fn write(&mut self, v: StrId) {
        *self = v.0 as StringT;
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

            /// Not stored: the C store's abs box is the game's own `SetAbsBox` ([`EntityStore::link_abs_box`]).
            fn abs_box_rule(&self) -> AbsBoxRule {
                AbsBoxRule::Standard
            }
            fn set_abs_box_rule(&mut self, _v: AbsBoxRule) {}

            /// `SV_InitEdict`'s part on the record (`sv_game.c:969-982`): `entvars_t` zeroed, `pContainingEntity`
            /// pointing back at the record, the four controllers at 0x7F. `free`, `serialnumber` and the private data
            /// are the slot hooks' ([`EntityStore::slot_init`]).
            fn reset(&mut self) {
                let r = region::current();
                // The back pointer comes from the block's raw base, never from `self` (rule 1).
                let me = r.index_of(self.0.get()).map_or(ptr::null_mut(), |i| r.ptr(i));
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

/// The game library's functions the slot hooks call: `DLL_FUNCTIONS::pfnSetAbsBox` and
/// `NEW_DLL_FUNCTIONS::pfnOnFreeEntPrivateData`.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameHooks {
    pub set_abs_box: Option<unsafe extern "C" fn(*mut Edict)>,
    pub on_free: Option<unsafe extern "C" fn(*mut Edict)>,
}

/// Why a store could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// This thread already has a C store (one game library per process, rule 6).
    RegionInUse,
    /// No edicts asked for, or too many to allocate.
    BadCapacity(usize),
}

impl core::fmt::Display for StoreError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StoreError::RegionInUse => write!(f, "this thread already has a C edict store"),
            StoreError::BadCapacity(n) => write!(f, "cannot allocate {n} edicts"),
        }
    }
}

impl std::error::Error for StoreError {}

/// The C store. Dropping it frees the edicts, the arena and the private data still allocated without calling the
/// game (deactivate the map first, as the C engine does before it unloads anything).
pub struct CEdictStore {
    base: NonNull<CEdict>,
    layout: Layout,
    cap: usize,
    len: usize,
    arena: Arena,
    mem: Rc<CMemory>,
    /// Shared with [`crate::CGame`], which clears it when dropped, so a slot freed afterwards never calls the game.
    hooks: Rc<Cell<GameHooks>>,
}

impl core::fmt::Debug for CEdictStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CEdictStore").field("capacity", &self.cap).field("len", &self.len).field("strings_used", &self.arena.used()).finish_non_exhaustive()
    }
}

/// `SV_FreePrivateData` (`sv_game.c:947-960`): if the slot has private data, the game's `OnFreeEntPrivateData` (with
/// the context withdrawn), then the block is freed if it is one of ours, and the pointer cleared. Used by the store's
/// slot hooks and by the `PvAllocEntPrivateData` and `FreeEntPrivateData` trampolines.
pub(crate) fn free_private(region: Region, mem: &CMemory, on_free: Option<unsafe extern "C" fn(*mut Edict)>, i: usize) {
    let p = region.ptr(i);
    if p.is_null() {
        return;
    }
    // SAFETY: `p` is a record of the block, derived from its raw base; no Rust reference to it is held.
    if unsafe { (*p).pvPrivateData }.is_null() {
        return;
    }
    if let Some(f) = on_free {
        report::enter("new.OnFreeEntPrivateData", region.serial(i).map(|s| (i as u16, s)), None);
        // SAFETY: the game's own function on a record of the block; the context is withdrawn for it.
        active::withdrawn(|| unsafe { f(p) });
        report::exit();
    }
    // C reads the field again after the call (`sv_game.c:956`).
    // SAFETY: as above.
    let pv = unsafe { (*p).pvPrivateData };
    if !pv.is_null() && !mem.free_private(pv) {
        report::note(format!("edict {i}: private data not allocated by the engine left to the game"));
    }
    // SAFETY: as above.
    unsafe { (*p).pvPrivateData = ptr::null_mut() };
}

impl CEdictStore {
    /// `max_edicts` cleared records and a string arena of `string_capacity` bytes. Installs the block as this
    /// thread's [`Region`].
    pub fn new(max_edicts: usize, string_capacity: usize) -> Result<CEdictStore, StoreError> {
        if max_edicts == 0 {
            return Err(StoreError::BadCapacity(0));
        }
        let layout = Layout::array::<CEdict>(max_edicts).map_err(|_| StoreError::BadCapacity(max_edicts))?;
        // SAFETY: a non-zero size. All-zero bytes are a valid `edict_t` (integers, floats, raw pointers).
        let base = NonNull::new(unsafe { alloc_zeroed(layout) } as *mut CEdict).ok_or(StoreError::BadCapacity(max_edicts))?;
        let region = Region::new(base.as_ptr() as *mut Edict, max_edicts);
        if !region::install(region) {
            // SAFETY: allocated just above with this layout.
            unsafe { dealloc(base.as_ptr() as *mut u8, layout) };
            return Err(StoreError::RegionInUse);
        }
        let store = CEdictStore { base, layout, cap: max_edicts, len: 0, arena: Arena::new(string_capacity), mem: Rc::new(CMemory::default()), hooks: Rc::default() };
        // `SV_LoadProgs` marks every edict free before the game is loaded (`sv_game.c:5320-5321`).
        for i in 0..max_edicts {
            // SAFETY: inside the block, from its raw base.
            unsafe { (*store.region().ptr(i)).free = 1 };
        }
        Ok(store)
    }

    /// The block as C sees it.
    pub fn region(&self) -> Region {
        Region::new(self.base.as_ptr() as *mut Edict, self.cap)
    }

    /// `globalvars_t::pStringBase`: the arena's first byte (a NUL).
    pub fn string_base(&self) -> *const c_char {
        self.arena.base() as *const c_char
    }

    /// Bytes of the arena in use, and its size.
    pub fn arena_usage(&self) -> (usize, usize) {
        (self.arena.used(), self.arena.capacity())
    }

    /// The private data, lent files and readable spans, shared with the adapter.
    pub fn memory(&self) -> Rc<CMemory> {
        Rc::clone(&self.mem)
    }

    /// The game's hooks: set when the library is loaded, cleared when its [`crate::CGame`] is dropped.
    pub(crate) fn hooks(&self) -> Rc<Cell<GameHooks>> {
        Rc::clone(&self.hooks)
    }

    /// The text of a `string_t`: in the arena, or (`MAKE_STRING` of the game's own data) in memory the adapter
    /// knows to be readable. Anything else is reported and read as empty.
    fn resolve(&self, id: StrId) -> &str {
        let off = id.0 as i32;
        let bytes = match self.arena.at(off as isize) {
            Some(b) => b,
            None => {
                // `pStringBase + offset`, with 32-bit wrap-around as in C; the pointer keeps the provenance of the
                // region found, never an integer's.
                let addr = (self.arena.base() as usize).wrapping_add(off as isize as usize);
                match self.mem.readable(addr) {
                    // SAFETY: `len` bytes from `p` lie inside one known region; C does not run while the returned
                    // borrow of `self` lives.
                    Some((p, len)) => until_nul(unsafe { core::slice::from_raw_parts(p, len) }),
                    None => {
                        report::unresolved_string(off);
                        return "";
                    }
                }
            }
        };
        match core::str::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                report::non_utf8_string(off);
                ""
            }
        }
    }
}

impl Drop for CEdictStore {
    fn drop(&mut self) {
        region::uninstall(self.region());
        // SAFETY: allocated in `new` with this layout; nothing uses the block after the store.
        unsafe { dealloc(self.base.as_ptr() as *mut u8, self.layout) };
    }
}

impl EntityStore for CEdictStore {
    type Rec = CEdict;

    fn len(&self) -> usize {
        self.len
    }
    fn capacity(&self) -> usize {
        self.cap
    }
    fn grow_to(&mut self, n: usize) {
        let n = n.min(self.cap);
        for i in self.len..n {
            // SAFETY: inside the block; a short-lived reference while C does not run.
            unsafe { &mut *self.base.as_ptr().add(i) }.reset();
        }
        self.len = self.len.max(n);
    }
    fn get(&self, index: usize) -> Option<&CEdict> {
        // SAFETY: inside the block (index < len <= cap).
        (index < self.len).then(|| unsafe { &*self.base.as_ptr().add(index) })
    }
    fn get_mut(&mut self, index: usize) -> Option<&mut CEdict> {
        // SAFETY: as in `get`; `&mut self` excludes other references the engine could hold.
        (index < self.len).then(|| unsafe { &mut *self.base.as_ptr().add(index) })
    }

    fn alloc_string(&mut self, s: &str) -> StrId {
        match self.arena.alloc(s) {
            Some(off) => StrId(off),
            None => {
                report::arena_full(s.len());
                StrId::EMPTY
            }
        }
    }
    fn string(&self, s: StrId) -> &str {
        self.resolve(s)
    }
    fn clear_strings(&mut self) {
        self.arena.clear();
    }

    fn slot_init(&mut self, index: usize, serial: u32) {
        let r = self.region();
        free_private(r, &self.mem, self.hooks.get().on_free, index);
        let p = r.ptr(index);
        if !p.is_null() {
            // SAFETY: a record of the block, from its raw base.
            unsafe {
                (*p).serialnumber = serial as i32;
                (*p).free = 0;
            }
        }
    }

    fn slot_free(&mut self, index: usize, serial: u32, freetime: f32) {
        let r = self.region();
        free_private(r, &self.mem, self.hooks.get().on_free, index);
        let p = r.ptr(index);
        if !p.is_null() {
            // SAFETY: as in `slot_init`.
            unsafe {
                (*p).freetime = freetime;
                (*p).serialnumber = serial as i32;
                (*p).free = 1;
            }
        }
    }

    fn link_abs_box(&mut self, index: usize) -> bool {
        let Some(f) = self.hooks.get().set_abs_box else { return false };
        let r = self.region();
        let p = r.ptr(index);
        if p.is_null() {
            return false;
        }
        report::enter("dll.SetAbsBox", r.serial(index).map(|s| (index as u16, s)), None);
        // SAFETY: the game's own function on a record of the block; the context is withdrawn for it, and the engine
        // holds no reference to the record during the link (it reads `absmin`/`absmax` back afterwards).
        active::withdrawn(|| unsafe { f(p) });
        report::exit();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_translate_pointers_and_strings() {
        let mut s = CEdictStore::new(8, 256).unwrap();
        assert_eq!(CEdictStore::new(8, 256).unwrap_err(), StoreError::RegionInUse, "one per thread");
        s.grow_to(4);
        let r = s.region();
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
        // SAFETY: reading back what C would see.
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
        assert_eq!(s.string(StrId(100_000)), "", "names no known memory");
        assert_eq!(report::snapshot().unresolved_strings, 1);
    }
}
