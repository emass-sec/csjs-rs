#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# csrs-bsp against goldsrc-rs on every BSP under $GAME_DATA (valve/ and cstrike/), offline, game data read-only.
# Output: out/xcheck.tsv (gitignored; map names and counts only).
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
mkdir -p "$HERE/out"
"$ROOT/scripts/cargo.sh" build -q --release --manifest-path experiments/bsp-goldsrc-xcheck/Cargo.toml \
  --target-dir experiments/bsp-goldsrc-xcheck/target
docker run --rm --network none -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" -v "$HERE/target/release:/bin-x:ro" -w /data \
  rust:1-bookworm sh -c 'find valve cstrike -type f -name "*.bsp" | sort | xargs /bin-x/bsp-goldsrc-xcheck' \
  > "$HERE/out/xcheck.tsv"
cut -f2 "$HERE/out/xcheck.tsv" | sort | uniq -c
