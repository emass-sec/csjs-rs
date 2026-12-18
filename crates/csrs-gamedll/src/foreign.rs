// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a `string_t` that names memory the adapter does not know (section 20.5, step 2; review M6): `MAKE_STRING`
//! of a stack buffer, of the library's own heap, or of a text the adapter returned and has since replaced. C reads
//! such a string directly; the adapter must not fault where C would not, nor create a Rust reference to memory it does
//! not own. So the bytes are **copied by the kernel** from this process into a buffer of ours with
//! `process_vm_readv` (pid = our own), which reports an unmapped address as an error instead of faulting. No Rust
//! pointer to the source memory is ever made; the read is the same one the game library makes with the same value.
//!
//! Only on the real target (i686 Linux, not under Miri). Elsewhere (the Miri stand-in, the 64-bit host tests) there is
//! no such read, and a `string_t` outside known memory reads as empty and is reported: it fails closed.

/// The longest string read this way, as the C engine's `MAX_SYSPATH`-sized buffers would never exceed it many times
/// over; a longer run without a NUL is treated as unreadable.
#[cfg_attr(not(all(target_os = "linux", target_arch = "x86", not(miri))), allow(dead_code))]
pub(crate) const MAX_FOREIGN: usize = 64 * 1024;

#[cfg(all(target_os = "linux", target_arch = "x86", not(miri)))]
mod imp {
    use core::ffi::{c_int, c_ulong, c_void};

    use super::MAX_FOREIGN;

    #[repr(C)]
    struct IoVec {
        base: *mut c_void,
        len: usize,
    }

    extern "C" {
        fn process_vm_readv(pid: c_int, local: *const IoVec, liovcnt: c_ulong, remote: *const IoVec, riovcnt: c_ulong, flags: c_ulong) -> isize;
        fn getpid() -> c_int;
    }

    const PAGE: usize = 4096;

    /// The bytes at `addr` up to (not including) the first NUL, or `None` when any byte before it is unreadable or
    /// there is no NUL within [`MAX_FOREIGN`] bytes.
    pub(crate) fn c_string(addr: usize) -> Option<Vec<u8>> {
        if addr == 0 {
            return None;
        }
        // SAFETY: no arguments.
        let pid = unsafe { getpid() };
        let mut out = Vec::new();
        let mut at = addr;
        let mut buf = [0u8; 256];
        while out.len() < MAX_FOREIGN {
            // Never cross a page boundary in one read: a string that ends before an unmapped page is still read.
            let n = buf.len().min(PAGE - at % PAGE);
            let local = IoVec { base: buf.as_mut_ptr().cast(), len: n };
            // The source is an address, not a pointer of ours: the kernel reads it.
            let remote = IoVec { base: at as *mut c_void, len: n };
            // SAFETY: one local vector over our own buffer of at least `n` bytes; the remote vector is only an
            // address the kernel checks.
            let got = unsafe { process_vm_readv(pid, &local, 1, &remote, 1, 0) };
            if got <= 0 {
                return None;
            }
            let got = got as usize;
            if let Some(z) = buf[..got].iter().position(|&b| b == 0) {
                out.extend_from_slice(&buf[..z]);
                return Some(out);
            }
            out.extend_from_slice(&buf[..got]);
            at = at.checked_add(got)?;
        }
        None
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86", not(miri))))]
mod imp {
    /// Not available on this target: always `None` (fail closed).
    pub(crate) fn c_string(_addr: usize) -> Option<Vec<u8>> {
        None
    }
}

pub(crate) use imp::c_string;

/// Whether this build can read foreign strings at all.
#[cfg(test)]
pub(crate) const AVAILABLE: bool = cfg!(all(target_os = "linux", target_arch = "x86", not(miri)));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_c_can_read_and_refuses_what_it_cannot() {
        let text = b"stack text\0after";
        let r = c_string(text.as_ptr() as usize);
        if AVAILABLE {
            assert_eq!(r.as_deref(), Some(&b"stack text"[..]));
            assert_eq!(c_string(0), None, "null");
            assert_eq!(c_string(1), None, "unmapped: an error, not a fault");
        } else {
            assert_eq!(r, None, "fails closed off the real target");
        }
    }
}
