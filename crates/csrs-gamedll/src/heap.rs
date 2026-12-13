// SPDX-License-Identifier: GPL-3.0-or-later
//! [`CHeap`]: every block of memory the game library can be given a pointer into that the store owns: the edict
//! block, its side table, the string arena and the private data, lent files and fixed blocks ([`CMemory`]).
//!
//! **Lifetime (rule 7, section 20.4; review C1).** The heap is owned jointly (`Rc`) by the store and by the
//! [`crate::CGame`] hosted on it, and it installs the thread's [`Region`] for exactly as long as it lives. So:
//! - dropping the store first frees nothing while the game lives;
//! - while a game lives, no second C store can be made on its thread (the region is taken), so a game can never be
//!   driven with another store's context;
//! - under a real library ([`crate::GameLibrary::process_global`]) the game leaks its share on purpose when it is
//!   dropped or its load fails, so the memory the library has seen is never freed.
//!
//! Nothing here calls C.

use core::ptr::NonNull;
use std::alloc::{alloc, alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::rc::Rc;

use csrs_abi::types::Edict;

use crate::cmem::{Arena, CMemory};
use crate::region::{self, Region, Side};

/// The protocol's entity limit (`MAX_EDICTS = 1 << MAX_ENTITY_BITS`, 13 bits; `csrs_delta::codec`): a store larger
/// than this could hold slots no client can be sent, and an `EntityId` index above 65,535 would be truncated
/// (review L1).
pub const MAX_EDICTS: usize = 1 << 13;

/// Why a store could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// This thread already has a live C store, or the memory of one a game still holds (one game library per
    /// process, rule 6).
    RegionInUse,
    /// No edicts asked for, more than [`MAX_EDICTS`], or too many to allocate.
    BadCapacity(usize),
}

impl core::fmt::Display for StoreError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StoreError::RegionInUse => write!(f, "this thread already has C edict memory (a store, or a game that holds one)"),
            StoreError::BadCapacity(n) => write!(f, "cannot make a store of {n} edicts (1 to {MAX_EDICTS})"),
        }
    }
}

impl std::error::Error for StoreError {}

pub(crate) struct CHeap {
    edicts: NonNull<Edict>,
    edict_layout: Layout,
    side: NonNull<Side>,
    side_layout: Layout,
    cap: usize,
    /// Interior mutability: the store appends through `&mut self` methods only, and its readers' `&` borrows end
    /// before any of those (section 20.5).
    pub(crate) arena: RefCell<Arena>,
    pub(crate) mem: CMemory,
}

impl core::fmt::Debug for CHeap {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CHeap").field("capacity", &self.cap).finish_non_exhaustive()
    }
}

impl CHeap {
    /// `max_edicts` zeroed records marked free (`SV_LoadProgs`, `sv_game.c:5320-5321`), their side table, and a
    /// string arena starting with one block of `string_capacity` bytes; installed as this thread's region.
    pub(crate) fn new(max_edicts: usize, string_capacity: usize) -> Result<Rc<CHeap>, StoreError> {
        if max_edicts == 0 || max_edicts > MAX_EDICTS {
            return Err(StoreError::BadCapacity(max_edicts));
        }
        if !region::current().base().is_null() {
            return Err(StoreError::RegionInUse);
        }
        // Everything that can fail or panic comes before the region is installed (review L2).
        let edict_layout = Layout::array::<Edict>(max_edicts).map_err(|_| StoreError::BadCapacity(max_edicts))?;
        let side_layout = Layout::array::<Side>(max_edicts).map_err(|_| StoreError::BadCapacity(max_edicts))?;
        let arena = RefCell::new(Arena::new(string_capacity));
        // SAFETY: a non-zero size. All-zero bytes are a valid `edict_t` (integers, floats, raw pointers).
        let edicts = NonNull::new(unsafe { alloc_zeroed(edict_layout) } as *mut Edict).ok_or(StoreError::BadCapacity(max_edicts))?;
        // SAFETY: a non-zero size; every entry is written below before any read.
        let Some(side) = NonNull::new(unsafe { alloc(side_layout) } as *mut Side) else {
            // SAFETY: allocated above with this layout.
            unsafe { dealloc(edicts.as_ptr() as *mut u8, edict_layout) };
            return Err(StoreError::BadCapacity(max_edicts));
        };
        for i in 0..max_edicts {
            // SAFETY: inside both blocks, from their raw bases; nothing else has seen them.
            unsafe {
                side.as_ptr().add(i).write(Side::default());
                (*edicts.as_ptr().add(i)).free = 1;
            }
        }
        let heap = CHeap { edicts, edict_layout, side, side_layout, cap: max_edicts, arena, mem: CMemory::default() };
        // Checked above on this thread, and nothing between could have installed one.
        let installed = region::install(heap.region());
        debug_assert!(installed);
        Ok(Rc::new(heap))
    }

    /// The block as C sees it.
    pub(crate) fn region(&self) -> Region {
        Region::new(self.edicts.as_ptr(), self.side.as_ptr(), self.cap)
    }

    pub(crate) fn capacity(&self) -> usize {
        self.cap
    }

    /// `globalvars_t::pStringBase`: the arena's first byte (a NUL).
    pub(crate) fn string_base(&self) -> *mut u8 {
        self.arena.borrow().base()
    }
}

impl Drop for CHeap {
    fn drop(&mut self) {
        region::uninstall(self.region());
        // SAFETY: allocated in `new` with these layouts; this is the last owner, so neither the store nor a game
        // can reach the blocks any more.
        unsafe {
            dealloc(self.edicts.as_ptr() as *mut u8, self.edict_layout);
            dealloc(self.side.as_ptr() as *mut u8, self.side_layout);
        }
    }
}
