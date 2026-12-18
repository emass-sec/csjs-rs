// SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! Deterministic single-precision math for csjs-rs: the same bits on every target.
//!
//! The server's movement code calls exactly one transcendental function, `sincosf`. On the
//! reference server that is glibc 2.36, whose `sinf`/`cosf`/`sincosf` are Arm's algorithm. This
//! crate is a Rust port of the Arm upstream code (`sincosf.rs`; licence and attribution there and
//! in `LICENSE`). It was verified on all 2^32 inputs against glibc 2.36 i386 and gives the same
//! digests on i686, x86_64 and wasm32 (`experiments/math-parity`, `docs/math-functions.md`).
//!
//! Rules that keep it target-independent, and that every change must keep:
//! - Only IEEE 754 basic operations (`+ - * /`) and exact conversions; nothing from the platform's libm.
//! - No fused multiply-add: `mul_add` is banned by `clippy.toml`. Rust never contracts `a * b + c` on
//!   its own and never applies value-changing (fast-math) optimisations.
//! - No x87: a 32-bit x86 build without SSE2 would evaluate `f64` in extended precision, so it is
//!   refused at compile time below.
//! - The default floating-point environment: round to nearest, no flush-to-zero or
//!   denormals-are-zero. Rust code never changes it; a host process that does (through MXCSR)
//!   would change results. `csrs-spy`'s `fpenv` measures it for the reference server.
//!
//! `atan2f` (S4-R R7) is the reference's glibc i386 result, the double-precision `atan2` rounded once, from a
//! translation of FreeBSD msun's fdlibm code (`atan2f.rs`). `acosf` and `powf` are not here: their choice waits for
//! the stages that need them (D15/D16 in `BUILD-PLAN.md`).

#![no_std]
#![forbid(unsafe_code)]

#[cfg(all(target_arch = "x86", not(target_feature = "sse2")))]
compile_error!("csrs-math needs SSE2 on 32-bit x86: x87 arithmetic would change the results (use i686, not i586)");

mod atan2f;
mod sincosf;

pub use atan2f::atan2f;
pub use sincosf::{cosf, sincosf, sinf};

/// The Arm optimized-routines revision the code was translated from.
pub const UPSTREAM: &str = "https://github.com/ARM-software/optimized-routines";
/// Commit of [`UPSTREAM`] (2026-12-04).
pub const UPSTREAM_COMMIT: &str = "414526d7a12976a70f882082ed25d8c8752fea35";
