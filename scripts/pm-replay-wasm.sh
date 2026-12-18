#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Replays a format v2 recording through pm-replay built for wasm32-unknown-emscripten with a
# statically linked movement library (experiments/client-parity/build-wasm.sh), under Node in the
# csrs-emsdk-rust image, offline. Arguments as scripts/pm-replay.sh, without the library:
#   scripts/pm-replay-wasm.sh <pmove-v2.bin> <out-prefix> [pm-replay options]
# RUST=1 replays the Rust port instead (csrs-pmove-dll linked in: scripts/build-pmove-wasm.sh); the
# report then hashes the pm_replay.wasm module itself.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
STREAM="$(realpath "${1:?stream}")"; PREFIX="${2:?out prefix}"; shift 2
if [ "${RUST:-0}" = 1 ]; then
  DIR="$ROOT/target/wasm-rust-pmove/wasm32-unknown-emscripten/release"; LIB="$DIR/pm_replay.wasm"; HINT=scripts/build-pmove-wasm.sh
else
  DIR="$ROOT/target/wasm32-unknown-emscripten/release"; LIB="$ROOT/target/s2/client/libclient_pm.a"; HINT=experiments/client-parity/build-wasm.sh
fi
[ -f "$DIR/pm-replay.js" ] || { echo "build it first: $HINT" >&2; exit 2; }
mkdir -p "$(dirname "$PREFIX")"; OUTDIR="$(realpath "$(dirname "$PREFIX")")"; BASE="$(basename "$PREFIX")"
docker run --rm --network none --user "$(id -u):$(id -g)" \
  --mount "type=bind,src=$DIR,dst=/b,readonly" \
  --mount "type=bind,src=$LIB,dst=/lib/libclient_pm.a,readonly" \
  --mount "type=bind,src=$STREAM,dst=/stream.bin,readonly" \
  --mount "type=bind,src=$OUTDIR,dst=/out" \
  -w /b csrs-emsdk-rust node --stack-size=8000 pm-replay.js \
  --lib /lib/libclient_pm.a --stream /stream.bin --report "/out/$BASE.md" --tsv "/out/$BASE.tsv" \
  --name "$(realpath --relative-to="$ROOT" "$STREAM")" "$@"
