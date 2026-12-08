#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Replays a format v2 recording through a game library (crates/csrs-spy/src/bin/pm-replay.rs).
#   scripts/pm-replay.sh <cs_server.so | image> <pmove-v2.bin> <out-prefix> [pm-replay options]
# "image" means the server image's own /csjs/cs_server.so (the original x87 build). Runs in the
# csjs-public-server image (its 32-bit runtime), offline, with the library and the stream mounted
# read-only. PM_REPLAY_DOCKER adds docker run arguments (for example the math-parity LD_PRELOAD shim:
# experiments/math-parity/README.md). Writes <out-prefix>.md and <out-prefix>.tsv (keep them under target/ or private/:
# the reports quote texture names from the recording). Exit status as pm-replay's.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LIB="${1:?library: path or image}"; STREAM="$(realpath "${2:?stream}")"; PREFIX="${3:?out prefix}"; shift 3
BIN="$ROOT/target/i686-unknown-linux-gnu/release/pm-replay"
[ -x "$BIN" ] || { echo "build it first: scripts/build-spy.sh" >&2; exit 2; }
mkdir -p "$(dirname "$PREFIX")"; OUTDIR="$(realpath "$(dirname "$PREFIX")")"; BASE="$(basename "$PREFIX")"
if [ "$LIB" = image ]; then LIBARG=/csjs/cs_server.so; LIBMOUNT=""
else LIBARG=/lib/cs_server.so; LIBMOUNT="--mount type=bind,src=$(realpath "$LIB"),dst=/lib/cs_server.so,readonly"; fi
# shellcheck disable=SC2086
docker run --rm --network none --user "$(id -u):$(id -g)" ${PM_REPLAY_DOCKER:-} \
  --mount "type=bind,src=$BIN,dst=/pm-replay,readonly" $LIBMOUNT \
  --mount "type=bind,src=$STREAM,dst=/stream.bin,readonly" \
  --mount "type=bind,src=$OUTDIR,dst=/out" \
  --entrypoint /pm-replay csjs-public-server \
  --lib "$LIBARG" --stream /stream.bin --report "/out/$BASE.md" --tsv "/out/$BASE.tsv" \
  --name "$(realpath --relative-to="$ROOT" "$STREAM")" "$@"
