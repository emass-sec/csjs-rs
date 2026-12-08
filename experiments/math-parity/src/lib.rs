// SPDX-License-Identifier: GPL-3.0-or-later
//! math-parity: which `sinf`/`cosf`/`sincosf`/`acosf`/`atan2f`/`powf` implementations agree bit
//! for bit? Implementations: glibc 2.36 (the server's), Arm optimized-routines upstream (C,
//! built here), the Rust `libm` crate, Emscripten's musl (in wasm, `wasm/`), and the Rust port
//! of Arm's sine and cosine (`port`: the `csrs-math` crate itself, so the exhaustive runs validate
//! the code `csrs-pmove` uses). README.md has the method and results.
pub mod digest;
pub use csrs_math as port;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
