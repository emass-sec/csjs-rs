#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the browser client's movement code (cs16-client pm_shared/*.cpp, read-only, unchanged) as
# a 32-bit game-library stand-in for pm-replay: target/s2/client/client_pm.so.
# Compiler: GCC 12.2 in csrs-ref-build (refs/README.md), the server references' compiler.
# Flags: the client's own (-O3 -DNDEBUG -fPIC -fms-extensions and its defines and include paths,
# from the client build's compile_commands.json) plus the SSE2 reference's IEEE flags.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
C="${CLIENT:-$HOME/code/csjs/game/cs16-client}"
OUT="$ROOT/target/s2/client"; mkdir -p "$OUT"
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$C:/c:ro" -v "$ROOT/experiments/client-parity:/w:ro" -v "$OUT:/o" -w /tmp csrs-ref-build sh -c '
set -e
I="-I/c/cl_dll/include -I/c/cl_dll/include/hud -I/c/cl_dll/include/studio -I/c/cl_dll/include/math -I/c/cl_dll -I/c/common -I/c/engine -I/c/pm_shared -I/c/dlls -I/c/game_shared -I/c/public -I/c/public/cl_dll -I/c/3rdparty/mainui_cpp -I/c/3rdparty/mainui_cpp/controls -I/c/3rdparty/mainui_cpp/menus -I/c/3rdparty/mainui_cpp/miniutl -I/c/cl_dll/particleman"
D="-DCLIENT_DLL -DCLIENT_WEAPONS -DHAVE_STRLCAT -DHAVE_STRLCPY -DLINUX -DSTDINT_H=<cstdint> -D_LINUX -D_strnicmp=strncasecmp -Dstricmp=strcasecmp -Dstrnicmp=strncasecmp"
F="-m32 -msse2 -mfpmath=sse -ffp-contract=off -fno-fast-math -O3 -DNDEBUG -fPIC -fms-extensions"
for f in pm_debug pm_math pm_shared; do g++ $D $I $F -w -c /c/pm_shared/$f.cpp -o $f.o; done
g++ $F -c /w/adapter.cpp -o adapter.o
g++ -m32 -shared -Wl,--no-undefined -o /o/client_pm.so pm_debug.o pm_math.o pm_shared.o adapter.o -lm
echo "$F" > /o/client_pm.flags; g++ --version | head -1 >> /o/client_pm.flags'
sha256sum "$OUT/client_pm.so"
