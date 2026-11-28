#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Ground truth: which game files does the unmodified server (production
# entrypoint: Metamod + AMXX + ReGameDLL) open while loading the map?
# Throwaway container (--rm), strace installed inside it only, game data
# read-only, no published ports. Writes out/<map>.server-opened.txt (paths only).
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
MAP="${MAP:-de_dust2}"
mkdir -p out
docker run --rm --user root --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
  --entrypoint sh csjs-public-server -c "
  apt-get update -qq >/dev/null 2>&1 && apt-get install -y -qq strace >/dev/null 2>&1
  timeout -s INT 25 strace -f -qq -e trace=openat -e status=successful -o /tmp/t \
    /csjs/xash -game cstrike -rodir /data -dll /csjs/cstrike/addons/metamod/dlls/metamod.so -console +maxplayers 16 +map $MAP >/dev/null 2>&1 || true
  grep -o '\"/data/[^\"]*\"' /tmp/t | tr -d '\"' | sed 's|^/data/||' | sort -u" > "out/$MAP.server-opened.txt"
wc -l < "out/$MAP.server-opened.txt"
