#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs the comparison on every BSP and WAD under $GAME_DATA (read-only mount,
# no network). Output: out/compare.tsv (gitignored; names and counts only).
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
mkdir -p "$HERE/out"
MOUNT="src=$GAME_DATA,dst=/data,readonly" "$ROOT/scripts/cargo.sh" build -q --release \
  --manifest-path experiments/goldsrc-rs-eval/Cargo.toml --target-dir experiments/goldsrc-rs-eval/target
docker run --rm --network none -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" -v "$HERE/target/release:/bin-eval:ro" -w /data \
  rust:1-bookworm sh -c 'find valve cstrike -type f \( -name "*.bsp" -o -name "*.wad" \) | sort | xargs /bin-eval/goldsrc-rs-eval' \
  > "$HERE/out/compare.tsv"
cut -f1,2 "$HERE/out/compare.tsv" | sort | uniq -c
