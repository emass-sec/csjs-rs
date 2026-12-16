#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the lag-compensation oracle (oracle.c) against the engine's unmodified engine/server/sv_pmove.c, read-only
# from the fork (~/code/csjs/game/engine, override with ENGINE), in csrs-ref-build (GCC 12.2, refs/README.md).
#   experiments/unlag-oracle/build.sh   -> target/unlag-oracle/oracle-x87 and oracle-sse2
# Flags as experiments/delta-oracle/build.sh: x87 the reference server's engine build, sse2 the same plus the SSE2
# reference's IEEE flags (D14). XASH_DEDICATED on, as the server build; unused functions dropped by the linker.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
E="${ENGINE:-$HOME/code/csjs/game/engine}"
OUT="$ROOT/target/unlag-oracle"; mkdir -p "$OUT"
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$E:/e:ro" -v "$ROOT/experiments/unlag-oracle:/w:ro" -v "$OUT:/o" -w /tmp csrs-ref-build timeout -s KILL 300 sh -c '
set -e
I="-I/e/engine/server -I/e/engine/client -I/e/engine/client/vgui -I/e/engine/common/soundlib -I/e/engine/platform -I/e/engine -I/e/engine/common -I/e/engine/common/imagelib -I/e/filesystem -I/e/public -I/e/common -I/e/pm_shared -I/e/3rdparty/library_suffix/include"
D="-DXASH_DEDICATED=1 -DXASH_GAMEDIR=\"valve\" -DXASH_LOW_MEMORY=0 -DENGINE_DLL=1 -D_GNU_SOURCE=1 -DALLOCA_H=<alloca.h> -DHAVE_TGMATH_H=1 -DHAVE_STRNCASECMP=1 -DHAVE_STRCASECMP=1 -DHAVE_STRCASESTR=1 -DHAVE_STRCHRNUL=1 -DHAVE_STRNLEN=1"
for v in x87 sse2; do
  F="-m32 -O3 -march=pentium-m -mtune=core2 -fno-pie -w"
  [ $v = sse2 ] && F="$F -mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math"
  mkdir -p $v
  gcc $F $I $D -ffunction-sections -fdata-sections -c /w/oracle.c -o $v/oracle.o
  gcc $F $I $D -ffunction-sections -fdata-sections -c /e/public/crtlib.c -o $v/crtlib.o
  gcc -m32 -no-pie -static -Wl,--gc-sections $v/*.o -o /o/oracle-$v -lm
  echo "$F" > /o/oracle-$v.flags
done
gcc --version | head -1 > /o/compiler.txt'
sha256sum "$OUT"/oracle-x87 "$OUT"/oracle-sse2 | sed "s#  .*/#  #"
