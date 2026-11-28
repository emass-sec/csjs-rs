#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Loads the stub into the unmodified engine from the local csjs-public-server
# image. No network, game data and the stub mounted read-only, container
# removed on exit (--rm) and stopped by `timeout` after DURATION seconds.
# GAME_DATA must point at your own prepared game-data directory.
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
DURATION="${DURATION:-20}"
docker run --rm --network none \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
  --mount "type=bind,src=$PWD/target/i686-unknown-linux-gnu/release,dst=/exp,readonly" \
  --entrypoint timeout csjs-public-server -s INT "$DURATION" \
  /csjs/xash -game cstrike -rodir /data -dll /exp/librust_gamedll_stub.so -console -dev 1 \
  +maxplayers 16 +map de_dust2 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > run.log || true
grep -a -E "\[rust\]|Dll loaded|EntityAPI|PhysicAPI|physics API|Started map|Host_Error|Sys_Error|ERROR|crash|Segmentation" run.log
echo "exit: engine ran until the ${DURATION}s timeout unless an error line appears above; full log in run.log (gitignored)"
