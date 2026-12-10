#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the delta oracle (oracle.c) against the engine's unmodified delta code, read-only from the
# fork (~/code/csjs/game/engine, override with ENGINE), in csrs-ref-build (GCC 12.2, refs/README.md).
#   experiments/delta-oracle/build.sh        -> target/delta-oracle/oracle-x87 and oracle-sse2
# x87: the flags of the reference server's engine build (-m32 -O3 -march=pentium-m -mtune=core2,
# from target/refs/engine-x87/build.log). sse2: the same plus the SSE2 reference's IEEE flags (D14).
# Differences from the engine build: XASH_DEDICATED is off, so the client-side readers
# (MSG_ReadClientData, MSG_ReadDeltaEntity) are compiled in; static linking; warnings off.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
E="${ENGINE:-$HOME/code/csjs/game/engine}"
OUT="$ROOT/target/delta-oracle"; mkdir -p "$OUT"
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$E:/e:ro" -v "$ROOT/experiments/delta-oracle:/w:ro" -v "$OUT:/o" -w /tmp csrs-ref-build sh -c '
set -e
I="-I/e/engine/server -I/e/engine/client -I/e/engine/client/vgui -I/e/engine/common/soundlib -I/e/engine/platform -I/e/engine -I/e/engine/common -I/e/engine/common/imagelib -I/e/filesystem -I/e/public -I/e/common -I/e/pm_shared -I/e/3rdparty/library_suffix/include"
D="-DXASH_GAMEDIR=\"valve\" -DXASH_LOW_MEMORY=0 -DENGINE_DLL=1 -D_GNU_SOURCE=1 -DALLOCA_H=<alloca.h> -DHAVE_TGMATH_H=1 -DHAVE_STRNCASECMP=1 -DHAVE_STRCASECMP=1 -DHAVE_STRCASESTR=1 -DHAVE_STRCHRNUL=1 -DHAVE_STRNLEN=1"
for v in x87 sse2; do
  F="-m32 -O3 -march=pentium-m -mtune=core2 -fno-pie -w"
  [ $v = sse2 ] && F="$F -mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math"
  mkdir -p $v
  for f in /e/engine/common/net_encode.c /e/engine/common/net_buffer.c /e/public/crtlib.c /w/oracle.c; do
    gcc $F $I $D -c $f -o $v/$(basename $f .c).o
  done
  gcc -m32 -no-pie -static $v/*.o -o /o/oracle-$v -lm
  echo "$F" > /o/oracle-$v.flags
done
gcc --version | head -1 > /o/compiler.txt'
sha256sum "$OUT"/oracle-x87 "$OUT"/oracle-sse2 | sed "s#  .*/#  #"
