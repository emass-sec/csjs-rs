#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs every math-parity measurement (README.md) and writes the outputs under target/s2/math/.
# Needs: the native binaries (cargo build for i686 and x86_64 in csrs-rust-i686), wasm/build.sh,
# wasm-port/build.sh, the server image csjs-public-server, and the deployed engine module
# ($CSJS/game/client/dist/runtime/xash.wasm). Steps can be picked: run-all.sh native wasm deployed port sample
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CSJS="${CSJS:-$HOME/code/csjs}"
O="$ROOT/target/s2/math"; B="$ROOT/experiments/math-parity/target"
EMSDK=emscripten/emsdk:4.0.23@sha256:86537645c51e44899812d29820ee3b64b96c321ebb2aba4416a04ceeb1bcde62
STEPS="${*:-native wasm deployed port sample}"
in_image() { docker run --rm --network none -u "$(id -u):$(id -g)" "$@"; }
for step in $STEPS; do case $step in
native) # E1 32-bit glibc (the server's), E2 64-bit glibc, both in the server image
  for e in "e1-i686 $B/i686-unknown-linux-gnu/release/exhaust" "e2-x86_64 $B/release/exhaust"; do set -- $e
    mkdir -p "$O/$1"; in_image --mount type=bind,src=$2,dst=/t,readonly --mount type=bind,src=$O/$1,dst=/o --entrypoint /t csjs-public-server /o $1; done ;;
wasm) # E3 Emscripten 4.0.23: musl against Arm built by emcc; 4 processes over the 256 chunks
  mkdir -p "$O/e3-wasm/diff"
  in_image -v "$O:/m" -w /m/wasm "$EMSDK" sh -c 'for r in "0 64" "64 128" "128 192" "192 256"; do set -- $r; node exhaust.js one /m/e3-wasm e3-wasm $1 $2 & done; wait'
  cat "$O"/e3-wasm/chunks-*.tsv > "$O/e3-wasm/chunks.tsv" ;;
deployed) # the deployed engine module's exported libm (what the client's side module calls)
  mkdir -p "$O/e4-deployed"
  in_image -v "$ROOT/experiments/math-parity/wasm:/w:ro" -v "$CSJS/game/client/dist/runtime:/r:ro" -w /w "$EMSDK" \
    node deployed.mjs /r/xash.wasm e4-deployed one 4 > "$O/e4-deployed/chunks.tsv"
  sha256sum "$CSJS/game/client/dist/runtime/xash.wasm" > "$O/e4-deployed/xash.wasm.sha256" ;;
port) # the Rust port and the libm crate on wasm32-unknown-unknown
  mkdir -p "$O/e5-rustwasm"
  in_image -v "$ROOT/experiments/math-parity/wasm-port:/w:ro" -w /w "$EMSDK" \
    node run.mjs target/wasm32-unknown-unknown/release/math_parity_wasm.wasm e5-rustwasm one 4 > "$O/e5-rustwasm/chunks.tsv" ;;
sample) # atan2f and powf on 2^28 deterministic samples each, everywhere
  for e in "e1-i686 $B/i686-unknown-linux-gnu/release/sample2" "e2-x86_64 $B/release/sample2"; do set -- $e
    in_image --mount type=bind,src=$2,dst=/t,readonly --mount type=bind,src=$O/$1,dst=/o --entrypoint /t csjs-public-server /o $1 28; done
  in_image -v "$O:/m" -w /m/wasm "$EMSDK" node exhaust.js two /m/e3-wasm e3-wasm 28
  in_image -v "$ROOT/experiments/math-parity/wasm:/w:ro" -v "$CSJS/game/client/dist/runtime:/r:ro" -w /w "$EMSDK" \
    node deployed.mjs /r/xash.wasm e4-deployed two 28 4 > "$O/e4-deployed/sample2.tsv"
  in_image -v "$ROOT/experiments/math-parity/wasm-port:/w:ro" -w /w "$EMSDK" \
    node run.mjs target/wasm32-unknown-unknown/release/math_parity_wasm.wasm e5-rustwasm two 28 4 > "$O/e5-rustwasm/sample2.tsv" ;;
*) echo "unknown step $step" >&2; exit 2 ;;
esac; done
