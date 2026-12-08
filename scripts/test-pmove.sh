#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs csrs-pmove's tests on every supported target, each in its build image, offline and as the
# host user: x86_64 and i686 Linux, and wasm32 (Emscripten 4.0.23 under Node). The synthetic course
# (tests/synthetic.rs) must give the same pinned digest everywhere; the source scan
# (tests/no_platform_math.rs) rejects platform math and fused multiply-add. Parity with the C code
# is a separate, heavier check on private recordings: scripts/s2-parity.sh.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
run() { image=$1; shift
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src "$@" "$image" sh -c "$CMD"; }
echo "== x86_64"
CMD="if cargo clippy -V >/dev/null 2>&1; then cargo clippy -q -p csrs-pmove -p csrs-pmove-dll --all-targets -- -D warnings; else echo 'clippy: not in this image, skipped'; fi; cargo test -q -p csrs-pmove" run rust:1-bookworm
echo "== i686"
CMD="cargo test -q -p csrs-pmove --target i686-unknown-linux-gnu" run csrs-rust-i686
echo "== wasm32-unknown-emscripten (node)"
CMD="cargo test -q -p csrs-pmove --target wasm32-unknown-emscripten" \
  run csrs-emsdk-rust -e CARGO_TARGET_WASM32_UNKNOWN_EMSCRIPTEN_RUNNER=node -e EM_CACHE=/src/target/.emcache
