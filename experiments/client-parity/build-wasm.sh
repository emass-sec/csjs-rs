#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The browser client's movement code (cs16-client pm_shared/*.cpp, unchanged) compiled by the
# client's Emscripten (4.0.23, pinned by digest) with the client's own flags (-O3 -DNDEBUG -fPIC
# -fms-extensions, defines and include paths from its compile_commands.json), linked statically
# into pm-replay built for wasm32-unknown-emscripten. libm is Emscripten's musl, the same code
# the deployed engine module exports to the client (experiments/math-parity).
# Output: target/wasm32-unknown-emscripten/release/pm-replay.{js,wasm}, target/s2/client/libclient_pm.a
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
C="${CLIENT:-$HOME/code/csjs/game/cs16-client}"
OUT="$ROOT/target/s2/client"; mkdir -p "$OUT"
docker image inspect csrs-emsdk-rust >/dev/null 2>&1 || docker build -q -t csrs-emsdk-rust -f "$ROOT/experiments/client-parity/emsdk-rust.Dockerfile" "$ROOT/experiments/client-parity"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e EM_CACHE=/tmp/emcache \
  -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true \
  -v "$C:/c:ro" -v "$ROOT:/src" -w /tmp csrs-emsdk-rust sh -c '
set -e
I="-I/c/cl_dll/include -I/c/cl_dll/include/hud -I/c/cl_dll/include/studio -I/c/cl_dll/include/math -I/c/cl_dll -I/c/common -I/c/engine -I/c/pm_shared -I/c/dlls -I/c/game_shared -I/c/public -I/c/public/cl_dll -I/c/3rdparty/mainui_cpp -I/c/3rdparty/mainui_cpp/controls -I/c/3rdparty/mainui_cpp/menus -I/c/3rdparty/mainui_cpp/miniutl -I/c/cl_dll/particleman"
D="-DCLIENT_DLL -DCLIENT_WEAPONS -DHAVE_STRLCAT -DHAVE_STRLCPY -DLINUX -DSTDINT_H=<cstdint> -D_LINUX -D_strnicmp=strncasecmp -Dclient_EXPORTS -Dstricmp=strcasecmp -Dstrnicmp=strncasecmp"
F="-O3 -DNDEBUG -fPIC -fms-extensions"
for f in pm_debug pm_math pm_shared; do em++ $D $I $F -w -c /c/pm_shared/$f.cpp -o $f.o; done
em++ -O3 -c /src/experiments/client-parity/adapter.cpp -o adapter.o
emar crs /src/target/s2/client/libclient_pm.a pm_debug.o pm_math.o pm_shared.o adapter.o
mkdir -p /src/target/s2/client/pm_obj && cp pm_debug.o pm_math.o pm_shared.o /src/target/s2/client/pm_obj/
echo "$F" > /src/target/s2/client/libclient_pm.flags; em++ --version | head -1 >> /src/target/s2/client/libclient_pm.flags
cd /src
RUSTFLAGS="-C link-arg=/src/target/s2/client/libclient_pm.a -C link-arg=-sNODERAWFS=1 -C link-arg=-sALLOW_MEMORY_GROWTH=1 -C link-arg=-sSTACK_SIZE=8388608 -C link-arg=-sEXIT_RUNTIME=1" \
  cargo build --release -p csrs-spy --bin pm-replay --target wasm32-unknown-emscripten'
ls -la "$ROOT/target/wasm32-unknown-emscripten/release/" | grep pm-replay
