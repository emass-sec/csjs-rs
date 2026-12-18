#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds pm-replay for wasm32-unknown-emscripten with the Rust movement port (csrs-pmove-dll,
# feature rust-pmove) linked in, in the csrs-emsdk-rust image (Emscripten 4.0.23, the client's
# toolchain), offline, as the host user. Run the result with RUST=1 scripts/pm-replay-wasm.sh.
# Output: target/wasm-rust-pmove/wasm32-unknown-emscripten/release/pm-replay.js, pm_replay.wasm
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e EM_CACHE=/src/target/.emcache \
  -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true -e CARGO_TARGET_DIR=/src/target/wasm-rust-pmove \
  -e RUSTFLAGS="-C link-arg=-sNODERAWFS=1 -C link-arg=-sALLOW_MEMORY_GROWTH=1 -C link-arg=-sSTACK_SIZE=8388608 -C link-arg=-sEXIT_RUNTIME=1" \
  -v "$ROOT:/src" -w /src csrs-emsdk-rust \
  cargo build --release -p csrs-spy --bin pm-replay --features rust-pmove --target wasm32-unknown-emscripten
ls -la "$ROOT/target/wasm-rust-pmove/wasm32-unknown-emscripten/release/" | grep pm-replay
