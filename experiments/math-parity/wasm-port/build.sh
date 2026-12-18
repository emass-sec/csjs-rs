#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the local csrs-rust-wasm image once (network: rustup target add), then the wasm module
# offline. Output: experiments/math-parity/wasm-port/target/wasm32-unknown-unknown/release/math_parity_wasm.wasm
set -eu
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
docker image inspect csrs-rust-wasm >/dev/null 2>&1 || docker build -q -t csrs-rust-wasm -f "$ROOT/experiments/math-parity/wasm-port/build-image.Dockerfile" "$ROOT/experiments/math-parity/wasm-port"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true \
  -v "$ROOT:/src" -w /src/experiments/math-parity/wasm-port csrs-rust-wasm sh -c \
  'cargo generate-lockfile --offline -q; cargo build -q --release --target wasm32-unknown-unknown'
