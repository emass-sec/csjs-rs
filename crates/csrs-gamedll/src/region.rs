// SPDX-License-Identifier: GPL-3.0-or-later
//! The edict block as plain address arithmetic: what the adapter needs to turn an `edict_t *` from C into a slot and
//! back without reaching through a reference to the store (which the engine borrows mutably while C runs).
//!
//! Found by Miri in the S4 task 5a spike: keeping `*const Store` taken from `&Store` dies at the engine's next
//! `&mut` borrow (Stacked Borrows). A [`Region`] keeps only the block's raw base and capacity.
//!
//! The current region is per thread ([`current`]): record accessors need it to turn the edict pointers in fields
//! (`owner`, `aiment`, …) into handles, and their signatures are the native trait's, with no room for it.

use core::ffi::c_int;
use core::mem::offset_of;
use core::ptr;
use std::cell::Cell;

use csrs_abi::types::{Edict, EntVars};
use csrs_game::EntityId;

/// The block of `capacity` C records starting at `base`.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    base: *mut Edict,
    cap: usize,
}

impl Region {
    pub const NONE: Region = Region { base: ptr::null_mut(), cap: 0 };

    /// `base` must come from the block's allocation itself (rule 1), and the block must hold `cap` records.
    pub(crate) fn new(base: *mut Edict, cap: usize) -> Self {
        Region { base, cap }
    }

    pub fn base(&self) -> *mut Edict {
        self.base
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// `NUM_FOR_EDICT` with the checks C leaves out: `None` for null, a pointer outside the block, or one not at a
    /// record's start. Compares addresses only; never reads through `p` (rule 2). Whether the slot is in use is
    /// another question ([`Region::is_valid`]).
    pub fn index_of(&self, p: *const Edict) -> Option<usize> {
        if self.base.is_null() || p.is_null() {
            return None;
        }
        let off = (p as usize).checked_sub(self.base as usize)?;
        let size = core::mem::size_of::<Edict>();
        (off % size == 0 && off / size < self.cap).then_some(off / size)
    }

    /// The slot of an `entvars_t *` (class functions, `FindEntityByVars`): the record whose `v` it is.
    pub fn index_of_vars(&self, p: *const EntVars) -> Option<usize> {
        if (p as usize) < offset_of!(Edict, v) {
            return None;
        }
        // Address arithmetic only: the result is compared, never dereferenced.
        self.index_of((p as *const u8).wrapping_sub(offset_of!(Edict, v)) as *const Edict)
    }

    /// The pointer C holds for slot `i` (`EDICT_NUM`), or null outside the block. Derived from the raw base.
    pub fn ptr(&self, i: usize) -> *mut Edict {
        if i < self.cap {
            // SAFETY: in bounds of the block's allocation.
            unsafe { self.base.add(i) }
        } else {
            ptr::null_mut()
        }
    }

    /// `SV_IsValidEdict` (`sv_game.c`, `SV_CheckEdict`): inside the block and not free. Reads the slot's `free`
    /// mirror, which the store keeps in step with the engine (`slot_init`, `slot_free`).
    pub fn is_valid(&self, i: usize) -> bool {
        // SAFETY: `ptr` is inside the block or null; reading a plain `int` of a record no Rust reference writes now.
        i < self.cap && unsafe { (*self.ptr(i)).free } == 0
    }

    /// The slot's `serialnumber` mirror.
    pub fn serial(&self, i: usize) -> Option<u32> {
        // SAFETY: as in `is_valid`.
        (i < self.cap).then(|| unsafe { (*self.ptr(i)).serialnumber } as u32)
    }

    /// The handle for an edict pointer in a field, with the slot's current serial (`docs/game-interface.md`,
    /// section 6: C pointers carry no serial, so a pointer reads as whoever holds the slot now).
    pub fn id_of(&self, p: *const Edict) -> Option<EntityId> {
        let i = self.index_of(p)?;
        Some(EntityId::new(i as u16, self.serial(i)?))
    }

    /// The edict pointer for a handle written into a field: null for `None` and for a handle that no longer names
    /// a slot in use with that serial (a native store keeps such a handle and never resolves it; C has only the
    /// pointer, so the C store refuses to point at the slot's next occupant).
    pub fn ptr_for(&self, e: Option<EntityId>) -> *mut Edict {
        match e {
            Some(e) if self.is_valid(usize::from(e.index())) && self.serial(usize::from(e.index())) == Some(e.serial()) => self.ptr(usize::from(e.index())),
            _ => ptr::null_mut(),
        }
    }

    /// `pfnEntOffsetOfPEntity`: the byte offset of a record in the block.
    pub fn offset_of(&self, i: usize) -> c_int {
        (i * core::mem::size_of::<Edict>()) as c_int
    }
}

thread_local! {
    static CURRENT: Cell<Region> = const { Cell::new(Region::NONE) };
}

/// The region of this thread's [`crate::CEdictStore`], or [`Region::NONE`].
pub fn current() -> Region {
    CURRENT.get()
}

/// Makes `r` this thread's region; `false` (and nothing changed) when another one is installed.
pub(crate) fn install(r: Region) -> bool {
    if !CURRENT.get().base.is_null() {
        return false;
    }
    CURRENT.set(r);
    true
}

/// Removes `r` if it is the installed one.
pub(crate) fn uninstall(r: Region) {
    if CURRENT.get().base == r.base {
        CURRENT.set(Region::NONE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers_are_checked_by_address() {
        let mut block: Vec<core::mem::MaybeUninit<Edict>> = Vec::with_capacity(4);
        let base = block.as_mut_ptr() as *mut Edict;
        let r = Region::new(base, 4);
        assert_eq!(r.index_of(r.ptr(3)), Some(3));
        assert_eq!(r.index_of(ptr::null()), None);
        assert_eq!(r.index_of(r.ptr(4)), None, "past the block");
        assert_eq!(r.index_of(base.wrapping_add(4)), None);
        assert_eq!(r.index_of((base as *mut u8).wrapping_add(1) as *const Edict), None, "not at a record's start");
        assert_eq!(r.index_of(base.wrapping_sub(1)), None, "before the block");
        let vars = unsafe { ptr::addr_of!((*r.ptr(2)).v) };
        assert_eq!(r.index_of_vars(vars), Some(2));
        assert_eq!(r.ptr(4), ptr::null_mut());
    }
}
