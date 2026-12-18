#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Rebuilds the browser client's game library (client_emscripten_wasm32.wasm) with the commands of
# the fork's game/client/Dockerfile, stage wasm-cs16, in the same image (pinned by digest), at the
# same path (/src), offline, and compares it with the deployed file. The client embeds __DATE__ (one
# string); SOURCE_DATE_EPOCH (honoured by clang) sets it to the deployed build's day, 2026-11-28. A byte-identical result shows
# that build-wasm.sh's compiler and flags are the deployed client's.
# Output: target/s2/client/rebuild/ (wasm, compile_commands.json, logs).
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CSJS="${CSJS:-$HOME/code/csjs}"
OUT="$ROOT/target/s2/client/rebuild"; mkdir -p "$OUT"
IMG=emscripten/emsdk:4.0.23@sha256:86537645c51e44899812d29820ee3b64b96c321ebb2aba4416a04ceeb1bcde62
docker run --rm --network none -e UID_GID="$(id -u):$(id -g)" -e SOURCE_DATE_EPOCH=1795867200 \
  -v "$CSJS/game/cs16-client:/ctx/cs16:ro" -v "$CSJS/game/engine/3rdparty/extras/xash-extras/gfx/fonts:/ctx/fonts:ro" \
  -v "$CSJS/licenses/valve-hl1-sdk:/ctx/lic:ro" -v "$OUT:/o" "$IMG" sh -c '
set -e
mkdir -p /src && cd /src && cp -a /ctx/cs16/. ./
mkdir -p 3rdparty/cs16client-extras/gfx/fonts 3rdparty/cs16client-extras/licenses/valve-hl1-sdk
cp -a /ctx/fonts/. 3rdparty/cs16client-extras/gfx/fonts/
cp /ctx/lic/LICENSE 3rdparty/cs16client-extras/licenses/valve-hl1-sdk/LICENSE
emcmake cmake -S . -B build -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/out -DBUILD_SERVER=OFF -DBUILD_BOTS=OFF \
  -DMAINUI_USE_STB=ON -DCMAKE_EXPORT_COMPILE_COMMANDS=ON > /o/configure.log 2>&1
cmake --build build --parallel 4 > /o/build.log 2>&1
cmake --install build > /o/install.log 2>&1
cp /out/cstrike/cl_dlls/client_emscripten_wasm32.wasm build/compile_commands.json /o/
cp build/cl_dll/CMakeFiles/client.dir/includes_CXX.rsp /o/ 2>/dev/null || true
mkdir -p /o/pm_obj && cp build/cl_dll/CMakeFiles/client.dir/__/pm_shared/*.o /o/pm_obj/
chown -R "$UID_GID" /o'
DEPLOYED="$CSJS/game/client/dist/runtime/client_emscripten_wasm32.wasm"
sha256sum "$OUT/client_emscripten_wasm32.wasm" "$DEPLOYED"
cmp "$OUT/client_emscripten_wasm32.wasm" "$DEPLOYED" && echo "byte-identical to the deployed client"
