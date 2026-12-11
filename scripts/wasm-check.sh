#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the crates meant to run in a browser for wasm32-unknown-unknown (no Emscripten, no WASI), offline,
# in the csrs-rust-wasm image, as the host user. A build check: wasm32-unknown-unknown has no test runner here.
# Usage: scripts/wasm-check.sh [crate...]     (default: the crates S4 declares wasm-ready)
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CRATES="${*:-csrs-text csrs-bsp csrs-world}"
PKGS=""; for c in $CRATES; do PKGS="$PKGS -p $c"; done
# shellcheck disable=SC2086
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-wasm \
  cargo build -q --release --target wasm32-unknown-unknown $PKGS
for c in $CRATES; do
  f="$ROOT/target/wasm32-unknown-unknown/release/lib$(echo "$c" | tr - _).rlib"
  [ -f "$f" ] && echo "$c: ok ($(wc -c < "$f") bytes rlib)" || { echo "$c: no rlib"; exit 1; }
done
