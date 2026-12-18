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

/// The string pool C reads directly (`pStringBase`), as blocks that are never moved, so every `string_t` the engine
/// hands out is the 32-bit difference between a string's address and block 0's start, which is
/// `globalvars_t::pStringBase`. Offset 0 holds a NUL, so offset 0 is the empty string, as `iStringNull` is in
/// ReGameDLL (`dlls/qstring.h`).
///
/// **Growth (D24, modification 1; review H3).** The 32-bit C engine allocates each string separately and never runs
/// out (`SV_AllocString`, `sv_game.c:3206`). The arena adds a block when the current one is full and never moves
/// one: on i686 a `string_t` is a wrapping 32-bit difference, so a block anywhere is addressable. On a 64-bit host
/// (tests only) a block more than ±2 GiB from block 0 cannot be named by a `string_t`; it is refused.
///
/// **Map changes (section 20.4).** [`Arena::clear`] returns the fill mark to the start of block 0 and keeps every
/// block for reuse in order, so the arena's size is the largest map's need, not the sum of all maps, and a
/// `string_t` C kept from the previous map reads whatever is there now, never freed memory.
///
/// Strings are never deduplicated, as in C.
#[derive(Debug)]
pub(crate) struct Arena {
    blocks: Vec<Block>,
    /// How far each block is filled; blocks after `cur` are kept for reuse and read as empty.
    filled: Vec<usize>,
    /// The block being filled.
    cur: usize,
}

impl Arena {
    /// One block of `capacity` bytes (at least 64) to start with; later blocks are as large, or as large as the
    /// string that needs them.
    pub(crate) fn new(capacity: usize) -> Arena {
        let block = Block::zeroed(capacity.max(64)).expect("string arena allocation");
        Arena { blocks: vec![block], filled: vec![1], cur: 0 }
    }

    /// `pStringBase`: block 0's first byte (a NUL).
    pub(crate) fn base(&self) -> *mut u8 {
        self.blocks[0].ptr.as_ptr()
    }

    /// Bytes in use, and bytes allocated, over all blocks.
    pub(crate) fn usage(&self) -> (usize, usize) {
        (self.filled[..=self.cur].iter().sum(), self.blocks.iter().map(|b| b.layout.size()).sum())
    }

    pub(crate) fn blocks(&self) -> usize {
        self.blocks.len()
    }

    /// The `string_t` of an address inside a block: its difference from `pStringBase`, when a 32-bit value can
    /// hold it (always on i686, where the difference wraps as C's does).
    fn offset(&self, p: *const u8) -> Option<u32> {
        let d = (p as isize).wrapping_sub(self.base() as isize);
        i32::try_from(d).ok().map(|d| d as u32)
    }

    /// `SV_AllocString`: the processed bytes and a NUL; the `string_t`, or `None` when no block can take them
    /// (allocation failure, or a 64-bit host's block out of a `string_t`'s reach).
    pub(crate) fn alloc(&mut self, s: &[u8]) -> Option<u32> {
        let text = process_escapes(s);
        let need = text.len() + 1;
        loop {
            let (b, used) = (&self.blocks[self.cur], self.filled[self.cur]);
            if used + need <= b.layout.size() {
                let p = b.ptr.as_ptr().wrapping_add(used);
                let off = self.offset(p)?;
                // SAFETY: `used + need` is inside the block; no reference to it exists (C does not run now, and the
                // store's readers hold `&` borrows that end before any `&mut` call such as this one).
                unsafe {
                    core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
                    *p.add(text.len()) = 0;
                }
                self.filled[self.cur] = used + need;
                return Some(off);
            }
            // The current block is full: the first block kept from an earlier map (all after `cur` are unused) that is
            // large enough, moved up to follow the current one; else a new block. The same sequence of allocations
            // after a `clear` therefore reuses the same blocks and allocates nothing.
            let next = self.cur + 1;
            if let Some(k) = (next..self.blocks.len()).find(|&k| self.blocks[k].layout.size() >= need) {
                let b = self.blocks.remove(k);
                self.blocks.insert(next, b);
                self.cur = next;
                self.filled[next] = 0;
                continue;
            }
            let size = self.blocks[0].layout.size().max(need);
            let block = Block::zeroed(size)?;
            self.offset(block.ptr.as_ptr())?;
            self.offset(block.ptr.as_ptr().wrapping_add(size))?;
            self.blocks.insert(next, block);
            self.filled.insert(next, 0);
            self.cur = next;
        }
    }

    /// Every string dropped (map change): the fill mark back to block 0's start, every block kept for reuse.
    pub(crate) fn clear(&mut self) {
        self.cur = 0;
        self.filled.iter_mut().for_each(|f| *f = 0);
        self.filled[0] = 1;
        // SAFETY: offset 0 is inside block 0.
        unsafe { *self.base() = 0 };
    }

    /// For a `string_t`: a pointer to its first byte, with the provenance of the block that holds it, and the bytes
    /// filled from there to the end of that block; `None` when it is outside every filled part.
    pub(crate) fn at(&self, off: i32) -> Option<(*const u8, usize)> {
        let addr = (self.base() as usize).wrapping_add(off as isize as usize);
        for (b, &used) in self.blocks[..=self.cur].iter().zip(&self.filled) {
            let start = b.ptr.as_ptr() as usize;
            if let Some(o) = addr.checked_sub(start).filter(|&o| o < used) {
                return Some((b.ptr.as_ptr().wrapping_add(o) as *const u8, used - o));
            }
        }
        None
    }
}

/// The bytes before the first NUL (all of them when there is none).
pub(crate) fn until_nul(b: &[u8]) -> &[u8] {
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
pub(crate) struct CMemory {
    private: RefCell<BTreeMap<usize, Block>>,
    files: RefCell<BTreeMap<usize, Block>>,
    /// Blocks of the engine's own that the game may `MAKE_STRING` (the map name, as `globalvars_t::mapname`): never
    /// freed while the memory lives, so a `string_t` into one stays readable.
    fixed: RefCell<BTreeMap<usize, Block>>,
    segments: RefCell<Vec<Span>>,
    /// Studio model data handed out by `pfnGetModelPtr` (S4 task 6c), one block per model path (lowercase): the
    /// first `studiohdr_t::length` bytes of the file, as `Mod_LoadStudioModel` copies them on a dedicated server
    /// (`mod_studio.c:1185-1190`). Kept as long as this memory, which under a real library is the process: a
    /// pointer the game keeps across a map change stays valid, and a model loaded again reuses its block, so the
    /// retention is bounded by the number of distinct studio models, not by the number of map loads.
    studio: RefCell<BTreeMap<String, Block>>,
}

impl CMemory {
    /// `pfnPvAllocEntPrivateData`'s allocation: `(size + 15) & ~15` zeroed bytes (`sv_game.c:2923-2936`), or null
    /// for a size that is not positive.
    pub(crate) fn alloc_private(&self, size: i64) -> *mut c_void {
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
    pub(crate) fn free_private(&self, p: *mut c_void) -> bool {
        self.private.borrow_mut().remove(&(p as usize)).is_some()
    }

    /// The private data blocks still allocated.
    pub(crate) fn private_count(&self) -> usize {
        self.private.borrow().len()
    }

    /// `COM_LoadFile`'s buffer: the bytes and a NUL after them (`FS_LoadFileFromArchive`, `filesystem/io.c:656-665`).
    pub(crate) fn lend_file(&self, bytes: &[u8]) -> *mut u8 {
        let Some(b) = Block::zeroed(bytes.len() + 1) else { return core::ptr::null_mut() };
        let p = b.ptr.as_ptr();
        // SAFETY: the block holds `len + 1` zeroed bytes.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
        self.files.borrow_mut().insert(p as usize, b);
        p
    }

    /// `COM_FreeFile`; `false` for a pointer that is not a lent file.
    pub(crate) fn return_file(&self, p: *mut c_void) -> bool {
        self.files.borrow_mut().remove(&(p as usize)).is_some()
    }

    pub(crate) fn file_count(&self) -> usize {
        self.files.borrow().len()
    }

    /// A zeroed block of `size` bytes that stays allocated, and readable for strings, as long as this memory.
    pub(crate) fn alloc_fixed(&self, size: usize) -> *mut u8 {
        let Some(b) = Block::zeroed(size.max(1)) else { return core::ptr::null_mut() };
        let p = b.ptr.as_ptr();
        self.fixed.borrow_mut().insert(p as usize, b);
        p
    }

    /// The studio data of `path` (any case), copied from `data` on first use, or the block already made for it. Null
    /// when the block cannot be allocated.
    pub(crate) fn studio(&self, path: &str, data: impl FnOnce() -> Option<Vec<u8>>) -> *mut u8 {
        let key = path.to_ascii_lowercase();
        if let Some(b) = self.studio.borrow().get(&key) {
            return b.ptr.as_ptr();
        }
        let Some(bytes) = data() else { return core::ptr::null_mut() };
        let Some(b) = Block::zeroed(bytes.len()) else { return core::ptr::null_mut() };
        let p = b.ptr.as_ptr();
        // SAFETY: the block holds at least `len` bytes.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
        self.studio.borrow_mut().insert(key, b);
        p
    }

    /// The block already made for `path` (any case), if there is one.
    pub(crate) fn studio_cached(&self, path: &str) -> Option<*mut u8> {
        self.studio.borrow().get(&path.to_ascii_lowercase()).map(|b| b.ptr.as_ptr())
    }

    /// The studio blocks made, and their bytes.
    pub(crate) fn studio_usage(&self) -> (usize, usize) {
        let m = self.studio.borrow();
        (m.len(), m.values().map(|b| b.layout.size()).sum())
    }

    /// Declares `len` bytes at `ptr` readable for strings (the library's mapped segments; a test's statics).
    pub(crate) fn add_readable(&self, ptr: *const u8, len: usize) {
        self.segments.borrow_mut().push(Span { ptr, len });
    }

    /// For an address C made into a `string_t`: a pointer to it with the provenance of the region that holds it,
    /// and the bytes left in that region. `None` when no known region holds it.
    pub(crate) fn readable(&self, addr: usize) -> Option<(*const u8, usize)> {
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
        let text = |a: &Arena, off: u32| a.at(off as i32).map(|(p, n)| until_nul(unsafe { core::slice::from_raw_parts(p, n) }).to_vec());
        assert_eq!(text(&a, 0), Some(vec![]));
        let x = a.alloc(b"ab\\nc").unwrap();
        assert_eq!(x, 1);
        assert_eq!(text(&a, x).as_deref(), Some(&b"ab\nc"[..]));
        let y = a.alloc(b"").unwrap();
        assert_ne!(y, 0, "an empty allocation is a new string, as in C");
        assert_eq!(text(&a, y).as_deref(), Some(&b""[..]));
        assert_eq!(a.at(-1), None);
        a.clear();
        assert_eq!(a.at(x as i32), None, "cleared");
    }

    #[test]
    fn the_arena_grows_by_blocks_that_never_move_and_reuses_them() {
        let mut a = Arena::new(64);
        let base = a.base();
        let text = |a: &Arena, off: u32| a.at(off as i32).map(|(p, n)| until_nul(unsafe { core::slice::from_raw_parts(p, n) }).to_vec());
        let ids: Vec<u32> = (0..50).map(|i| a.alloc(format!("string number {i}").as_bytes()).unwrap()).collect();
        assert!(a.blocks() > 1, "grew");
        assert_eq!(a.base(), base, "block 0 never moves");
        for (i, &id) in ids.iter().enumerate() {
            assert_eq!(text(&a, id).unwrap(), format!("string number {i}").into_bytes(), "every string still readable after growth");
        }
        let long = vec![b'x'; 500];
        let l = a.alloc(&long).unwrap();
        assert_eq!(text(&a, l).unwrap(), long, "a string longer than a block gets a block of its own");
        let (blocks, (_, size)) = (a.blocks(), a.usage());
        a.clear();
        for i in 0..50 {
            a.alloc(format!("string number {i}").as_bytes()).unwrap();
        }
        a.alloc(&long).unwrap();
        assert_eq!((a.blocks(), a.usage().1), (blocks, size), "the same map again reuses the blocks: no growth");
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
