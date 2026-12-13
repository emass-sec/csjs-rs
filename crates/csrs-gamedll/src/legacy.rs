// SPDX-License-Identifier: GPL-3.0-or-later
//! The C game library's hooks the engine runs in the middle of its own work (`docs/game-interface.md`, section 20;
//! review H2 and M7): [`CLegacy`] implements `csrs_game::LegacyHooks` for ReGameDLL, and [`free_private`] is
//! `SV_FreePrivateData`, which the engine calls through it and two trampolines call directly.
//!
//! Each call into the game lends exactly the context it was given ([`active::with_active`]), so ReGameDLL may call
//! the engine from `OnFreeEntPrivateData` and `SetAbsBox` as it does in C (`DefaultDeploy`'s `ALLOC_STRING`,
//! `CPointBaseCommand::OnDestroy`'s server commands); every such re-entry works on a child of the engine's borrow.

use core::cell::Cell;
use core::ptr;

use csrs_abi::types::Edict;
use csrs_game::{Context, LegacyHooks};

use crate::active;
use crate::heap::CHeap;
use crate::region;
use crate::report;
use crate::store::CEdictStore;

/// `DLL_FUNCTIONS::pfnSetAbsBox` and `NEW_DLL_FUNCTIONS::pfnOnFreeEntPrivateData`, installed on the engine with
/// [`crate::CGame::legacy_hooks`].
pub(crate) struct CLegacy {
    pub set_abs_box: Option<unsafe extern "C" fn(*mut Edict)>,
    pub on_free: Option<unsafe extern "C" fn(*mut Edict)>,
    /// Cleared when the `CGame` goes: an engine that outlives its game must not call into it any more.
    pub live: Cell<bool>,
    /// Set when the engine installs the hooks; the game refuses to run without them (they carry C behaviour).
    pub attached: Cell<bool>,
}

impl LegacyHooks<CEdictStore> for CLegacy {
    fn attached(&self) {
        self.attached.set(true);
    }

    fn free_private(&self, cx: &mut dyn Context<Store = CEdictStore>, slot: usize) {
        if !self.live.get() {
            return;
        }
        let Some(heap) = crate::adapter::with(|a| a.heap.clone()) else { return };
        free_private(cx, &heap, self.on_free, slot);
    }

    /// The game's `SetAbsBox` (`sv_world.c:636`), for a slot no native class claimed (review M5): a slot whose rule a
    /// native class set gets that rule from the engine instead.
    fn abs_box(&self, cx: &mut dyn Context<Store = CEdictStore>, slot: usize) -> bool {
        let (Some(f), true) = (self.set_abs_box, self.live.get()) else { return false };
        let r = region::current();
        let (p, side) = (r.ptr(slot), r.side(slot));
        if p.is_null() {
            return false;
        }
        // SAFETY: the side table entry of a slot of the block; no reference covers it.
        if unsafe { (*side).native } {
            return false;
        }
        let at = report::enter("dll.SetAbsBox", r.serial(slot).map(|s| (slot as u16, s)), None);
        report::top_time_is(at, cx.time());
        // SAFETY: the game's own function on a record of the block, derived from its raw base (rule 1); the engine
        // holds no reference to the record during the link and reads `absmin`/`absmax` back afterwards. The context
        // it was given is lent for the call (rule 4).
        active::with_active(&mut *cx, || unsafe { f(p) });
        report::exit();
        report::reraise_if_poisoned();
        if let Some(id) = r.id_of(p) {
            report::state_facts(report::last_exited(), "r.", &*cx, id, &["absmin", "absmax", "org", "vel"]);
        }
        true
    }
}

/// `SV_FreePrivateData` (`sv_game.c:947-960`): if the slot has private data, the game's `OnFreeEntPrivateData` with
/// `cx` lent, then the block freed if it is one of ours (C reads the field again after the call, `:956`), and the
/// pointer cleared.
pub(crate) fn free_private<'a>(cx: &'a mut (dyn Context<Store = CEdictStore> + 'a), heap: &CHeap, on_free: Option<unsafe extern "C" fn(*mut Edict)>, i: usize) {
    let r = region::current();
    let p = r.ptr(i);
    if p.is_null() {
        return;
    }
    // SAFETY: a record of the block, derived from its raw base; `pvPrivateData` lies outside `entvars_t`, so no record
    // reference covers it (rule 3).
    if unsafe { (*p).pvPrivateData }.is_null() {
        return;
    }
    if let Some(f) = on_free {
        let at = report::enter("new.OnFreeEntPrivateData", r.serial(i).map(|s| (i as u16, s)), None);
        report::top_time_is(at, cx.time());
        // SAFETY: the game's own function on a record of the block; `cx` is lent for the call (rule 4).
        active::with_active(cx, || unsafe { f(p) });
        report::exit();
        report::reraise_if_poisoned();
    }
    // SAFETY: as above.
    let pv = unsafe { (*p).pvPrivateData };
    if !pv.is_null() && !heap.mem.free_private(pv) {
        report::note(format!("edict {i}: private data not allocated by the engine left to the game"));
    }
    // SAFETY: as above.
    unsafe { (*p).pvPrivateData = ptr::null_mut() };
}
