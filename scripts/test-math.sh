#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs csrs-math's regression tests (glibc 2.36 golden values) on every supported target, each in
# its build image, offline and as the host user: x86_64 and i686 Linux, and wasm32 (Emscripten
# 4.0.23 under Node, the browser client's toolchain). The test suite itself rejects platform math
# and fused multiply-add in the sources (tests/no_platform_math.rs); clippy (clippy.toml) runs too
# when the image has it.
# Usage: scripts/test-math.sh          fast tests (edges, stride) on all targets
#        ALL=1 scripts/test-math.sh    also the exhaustive 2^32 test (seconds natively, longer
#                                      under Node: wasm runs it on one thread)
# The wasm32-unknown-unknown target is covered by experiments/math-parity (run-all.sh port).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ARGS=""; [ "${ALL:-0}" = 1 ] && ARGS="--release -- --include-ignored"
run() { image=$1; shift
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src "$@" "$image" sh -c "$CMD"; }
echo "== x86_64"
CMD="if cargo clippy -V >/dev/null 2>&1; then cargo clippy -q -p csrs-math --all-targets -- -D warnings; else echo 'clippy: not in this image, skipped'; fi; cargo test -q -p csrs-math $ARGS" run rust:1-bookworm
echo "== i686"
CMD="cargo test -q -p csrs-math --target i686-unknown-linux-gnu $ARGS" run csrs-rust-i686
echo "== wasm32-unknown-emscripten (node)"
CMD="cargo test -q -p csrs-math --target wasm32-unknown-emscripten $ARGS" \
  run csrs-emsdk-rust -e CARGO_TARGET_WASM32_UNKNOWN_EMSCRIPTEN_RUNNER=node -e EM_CACHE=/src/target/.emcache
