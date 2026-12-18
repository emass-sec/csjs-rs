# SPDX-License-Identifier: GPL-3.0-or-later
# Local image for math-parity's Rust-on-wasm check: the i686 build image plus the
# wasm32-unknown-unknown standard library. Built once by wasm-port/build.sh; never pushed.
FROM csrs-rust-i686
RUN rustup target add wasm32-unknown-unknown
