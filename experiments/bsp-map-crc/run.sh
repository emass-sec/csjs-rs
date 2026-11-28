#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds and runs the BSP-header / map-CRC reader inside a throwaway rust:1-bookworm
# container (--rm). Game data is mounted read-only and never copied.
# GAME_DATA must point at your own prepared game-data directory.
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
MAP="${MAP:-de_dust2}"
docker run --rm --network none -v "$PWD":/w -w /w -e CARGO_TARGET_DIR=/w/target \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" rust:1-bookworm sh -c "
  cargo build -q --release --offline && ./target/release/bsp-map-crc /data/cstrike/maps/$MAP.bsp"
python3 -I crc_check.py "$GAME_DATA/cstrike/maps/$MAP.bsp"
