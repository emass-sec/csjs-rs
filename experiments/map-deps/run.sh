#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds and runs map-deps in a throwaway rust:1-bookworm container (--rm, no
# network). Game data mounted read-only. Output (file names and sizes only) goes
# to out/ (gitignored).
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
MAP="${MAP:-de_dust2}"
mkdir -p out
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/tmp/cargo \
  -v "$PWD":/w -w /w -e CARGO_TARGET_DIR=/w/target \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" rust:1-bookworm sh -c "
  cargo build -q --release --offline && ./target/release/map-deps /data $MAP" > "out/$MAP.static.tsv"
