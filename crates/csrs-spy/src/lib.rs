// SPDX-License-Identifier: GPL-3.0-or-later
//! S0.5 spy shim (BUILD-PLAN.md, stage S0.5). The engine loads this library in place of the game
//! library (`-dll`); it forwards every call to the real ReGameDLL and records:
//! - the **census**: calls per `enginefuncs_t` slot (159 counting trampolines),
//! - **user messages**: `pfnMessageBegin` / `pfnWrite*` / `pfnMessageEnd` payloads by name,
//! - **`PM_Move` records** (format v1, `pmove.bin`): player state, command and move variables before and after each call,
//! - **movement with world queries** (format v2, `pmove-v2.bin`, `pmq.rs`): every `PM_Init`/`PM_Move` call with its
//!   entities and every callback (traces, contents, hulls, randomness, time, sounds, events) in order, plus client commands.
//! - optionally, a **movement-coverage director** (`director.rs`): scripted fake players for targeted recordings.
//! - optionally (`CSRS_SPY_CALLLOG=1`), the **engine-call log** (`calllog.rs`, `ffi_calllog.rs`, S4 task 2b): the calls in
//!   both directions between the engine and the game library, typed, nested and in order (`calllog.jsonl`).
//! - optionally (`CSRS_SPY_BSPDUMP=1`), the **model dump** (`mdump.rs`, `ffi_mdump.rs`, S4 task 3a): every brush model
//!   the engine loaded, read once at the first `StartFrame` through the engine's physics interface, with pointers
//!   turned into indices (`models.bin`, format `CSRSMD01`).
//!
//! - **`rngtrace`** (S4 task 6a, host-side only): reading the C engine's generator trace and replaying it on the
//!   Rust generator, and the call log walk that counts the director's bot-command seeds.
//!
//! Output goes to `$CSRS_SPY_OUT` (default `/out`): `census.tsv`, `messages.jsonl`, `usermsgs.tsv`,
//! `pmove.bin`, `pmove-v2.bin`, `spy.log`, and when asked `calllog.jsonl` and `models.bin`. The FFI layer is built for i686 Linux only; the recording logic is
//! target-independent and unit-tested on the host.
pub use csrs_abi::names;
pub mod calllog;
pub mod compare;
pub mod coverage;
pub mod director;
pub mod fpenv;
pub mod mdump;
pub mod pmq;
pub mod record;
pub mod rngtrace;
pub mod stream;
pub mod vqr;
pub mod wqr;

#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_calllog;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_pm;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_director;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_blend;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_mdump;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_reask;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_wqrandom;
#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod ffi_visrandom;
