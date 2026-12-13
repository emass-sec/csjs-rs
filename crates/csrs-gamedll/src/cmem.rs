// SPDX-License-Identifier: GPL-3.0-or-later
//! The memory C holds pointers into besides the edicts: the string arena (`pStringBase`), entity private data
//! (`PvAllocEntPrivateData`), files lent to the game (`LoadFileForMe`), and what is known to be readable for
//! strings the game makes itself (`MAKE_STRING` of its own data: the library's mapped segments).
//!
//! Every block comes from `std::alloc` and is published to C from that raw pointer (rule 1). Nothing here calls C.

use core::ffi::c_void;
use core::ptr::NonNull;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::BTreeMap;

use csrs_game::strings::process_escapes;

/// One allocation C was given.
#[derive(Debug)]
struct Block {
    ptr: NonNull<u8>,
    layout: Layout,
}

impl Block {
    /// A zeroed block of at least `size` bytes, 16-byte aligned (`Mem_Calloc`).
    fn zeroed(size: usize) -> Option<Block> {
        let layout = Layout::from_size_align(size.max(1), 16).ok()?;
        // SAFETY: the layout has a non-zero size.
        let ptr = NonNull::new(unsafe { alloc_zeroed(layout) })?;
        Some(Block { ptr, layout })
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: allocated with this layout in `zeroed`.
        unsafe { dealloc(self.ptr.as_ptr(), self.layout) };
    }
}

/// The string pool C reads directly: one fixed block, never moved, so every `string_t` the engine hands out is an
/// offset from its start, which is `globalvars_t::pStringBase`. Offset 0 holds a NUL, so `StrId(0)` is the empty
/// string, as `iStringNull` is in ReGameDLL (`dlls/qstring.h`).
///
/// The 32-bit C engine allocates each string separately and never runs out (`SV_AllocString`, `sv_game.c:3206`);
/// a fixed arena can, and then refuses loudly ([`crate::report`]) instead of growing, because C may keep pointers
/// into it. Strings are never deduplicated, as in C.
#[derive(Debug)]
pub struct Arena {
    block: Block,
    used: usize,
}

impl Arena {
    pub fn new(capacity: usize) -> Arena {
        let block = Block::zeroed(capacity.max(64)).expect("string arena allocation");
        Arena { block, used: 1 }
    }

    /// `pStringBase`.
    pub fn base(&self) -> *mut u8 {
        self.block.ptr.as_ptr()
    }

    pub fn capacity(&self) -> usize {
        self.block.layout.size()
    }

    pub fn used(&self) -> usize {
        self.used
    }

    /// `SV_AllocString`: the processed text and a NUL; its offset, or `None` when the arena is full.
    pub fn alloc(&mut self, s: &str) -> Option<u32> {
        let text = process_escapes(s);
        let bytes = text.as_bytes();
        let need = bytes.len() + 1;
        if self.used + need > self.capacity() || self.used + need > i32::MAX as usize {
            return None;
        }
        let off = self.used;
        // SAFETY: `off + need` is inside the block; no reference to the block exists (C does not run now).
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.base().add(off), bytes.len());
            *self.base().add(off + bytes.len()) = 0;
        }
        self.used += need;
        Some(off as u32)
    }

    /// Every string dropped (map change). The memory stays where it is: a `string_t` C kept from the previous map
    /// reads whatever is there now, never freed memory.
    pub fn clear(&mut self) {
        self.used = 1;
        // SAFETY: offset 0 is inside the block.
        unsafe { *self.base() = 0 };
    }

    /// The bytes from `off` to the next NUL, when `off` is inside the used part.
    pub fn at(&self, off: isize) -> Option<&[u8]> {
        let off = usize::try_from(off).ok().filter(|&o| o < self.used)?;
        // SAFETY: `off..used` is inside the block and initialised (zeroed, then written by `alloc`).
        let tail = unsafe { core::slice::from_raw_parts(self.base().add(off), self.used - off) };
        Some(until_nul(tail))
    }
}

/// The bytes before the first NUL (all of them when there is none).
pub fn until_nul(b: &[u8]) -> &[u8] {
    b.iter().position(|&c| c == 0).map_or(b, |n| &b[..n])
}

/// A region known to be readable, by start address: a block of ours, or a span of the library's mapping.
#[derive(Clone, Copy, Debug)]
struct Span {
    ptr: *const u8,
    len: usize,
}

/// Private data, lent files and known-readable spans. Shared (`Rc`) by the store, whose slot hooks free private
/// data, and the adapter, whose trampolines allocate it. Borrows of the inner cells never span a call into C.
#[derive(Debug, Default)]
pub struct CMemory {
    private: RefCell<BTreeMap<usize, Block>>,
    files: RefCell<BTreeMap<usize, Block>>,
    /// Blocks of the engine's own that the game may `MAKE_STRING` (the map name, as `globalvars_t::mapname`): never
    /// freed while the memory lives, so a `string_t` into one stays readable.
    fixed: RefCell<BTreeMap<usize, Block>>,
    segments: RefCell<Vec<Span>>,
}

impl CMemory {
    /// `pfnPvAllocEntPrivateData`'s allocation: `(size + 15) & ~15` zeroed bytes (`sv_game.c:2923-2936`), or null
    /// for a size that is not positive.
    pub fn alloc_private(&self, size: i64) -> *mut c_void {
        let Ok(size) = usize::try_from(size) else { return core::ptr::null_mut() };
        if size == 0 {
            return core::ptr::null_mut();
        }
        let Some(b) = Block::zeroed((size + 15) & !15) else { return core::ptr::null_mut() };
        let p = b.ptr.as_ptr();
        self.private.borrow_mut().insert(p as usize, b);
        p.cast()
    }

    /// Frees a private data block of ours; `false` for a pointer that is not one (`Mem_IsAllocatedExt` in C).
    pub fn free_private(&self, p: *mut c_void) -> bool {
        self.private.borrow_mut().remove(&(p as usize)).is_some()
    }

    /// The private data blocks still allocated.
    pub fn private_count(&self) -> usize {
        self.private.borrow().len()
    }

    /// `COM_LoadFile`'s buffer: the bytes and a NUL after them (`FS_LoadFileFromArchive`, `filesystem/io.c:656-665`).
    pub fn lend_file(&self, bytes: &[u8]) -> *mut u8 {
        let Some(b) = Block::zeroed(bytes.len() + 1) else { return core::ptr::null_mut() };
        let p = b.ptr.as_ptr();
        // SAFETY: the block holds `len + 1` zeroed bytes.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
        self.files.borrow_mut().insert(p as usize, b);
        p
    }

    /// `COM_FreeFile`; `false` for a pointer that is not a lent file.
    pub fn return_file(&self, p: *mut c_void) -> bool {
        self.files.borrow_mut().remove(&(p as usize)).is_some()
    }

    pub fn file_count(&self) -> usize {
        self.files.borrow().len()
    }

    /// A zeroed block of `size` bytes that stays allocated, and readable for strings, as long as this memory.
    pub fn alloc_fixed(&self, size: usize) -> *mut u8 {
        let Some(b) = Block::zeroed(size.max(1)) else { return core::ptr::null_mut() };
        let p = b.ptr.as_ptr();
        self.fixed.borrow_mut().insert(p as usize, b);
        p
    }

    /// Declares `len` bytes at `ptr` readable for strings (the library's mapped segments; a test's statics).
    pub fn add_readable(&self, ptr: *const u8, len: usize) {
        self.segments.borrow_mut().push(Span { ptr, len });
    }

    /// For an address C made into a `string_t`: a pointer to it with the provenance of the region that holds it,
    /// and the bytes left in that region. `None` when no known region holds it.
    pub fn readable(&self, addr: usize) -> Option<(*const u8, usize)> {
        let find = |m: &BTreeMap<usize, Block>| {
            let (&start, b) = m.range(..=addr).next_back()?;
            let off = addr - start;
            (off < b.layout.size()).then(|| (b.ptr.as_ptr().wrapping_add(off) as *const u8, b.layout.size() - off))
        };
        if let Some(r) = find(&self.private.borrow()) {
            return Some(r);
        }
        if let Some(r) = find(&self.files.borrow()) {
            return Some(r);
        }
        if let Some(r) = find(&self.fixed.borrow()) {
            return Some(r);
        }
        self.segments.borrow().iter().find_map(|s| {
            let off = addr.checked_sub(s.ptr as usize)?;
            (off < s.len).then(|| (s.ptr.wrapping_add(off), s.len - off))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arena_hands_out_offsets_and_processes_escapes() {
        let mut a = Arena::new(64);
        assert_eq!(a.at(0), Some(&b""[..]));
        let x = a.alloc("ab\\nc").unwrap();
        assert_eq!(x, 1);
        assert_eq!(a.at(x as isize), Some(&b"ab\nc"[..]));
        let y = a.alloc("").unwrap();
        assert_ne!(y, 0, "an empty allocation is a new string, as in C");
        assert_eq!(a.at(y as isize), Some(&b""[..]));
        assert!(a.alloc(&"x".repeat(100)).is_none(), "full: refused, not grown");
        assert_eq!(a.at(-1), None);
        assert_eq!(a.at(a.used() as isize), None);
        a.clear();
        assert_eq!(a.at(x as isize), None);
    }

    #[test]
    fn private_data_and_files_are_tracked() {
        let m = CMemory::default();
        assert!(m.alloc_private(0).is_null());
        assert!(m.alloc_private(-4).is_null());
        let p = m.alloc_private(20);
        assert_eq!(p as usize % 16, 0);
        let (q, left) = m.readable(p as usize + 5).unwrap();
        assert_eq!(q as usize, p as usize + 5);
        assert_eq!(left, 32 - 5, "rounded up to 16");
        assert!(m.free_private(p));
        assert!(!m.free_private(p), "only once");
        let f = m.lend_file(b"abc");
        // SAFETY: the lent buffer holds 4 bytes.
        assert_eq!(unsafe { core::slice::from_raw_parts(f, 4) }, b"abc\0");
        assert!(m.return_file(f.cast()));
        assert!(m.readable(f as usize).is_none());
        static TEXT: [u8; 6] = *b"hello\0";
        m.add_readable(TEXT.as_ptr(), TEXT.len());
        assert_eq!(m.readable(TEXT.as_ptr() as usize + 1).map(|r| r.1), Some(5));
    }
}
