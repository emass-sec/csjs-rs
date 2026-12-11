#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds harness.c with the engine's public/crtlib.c (read-only mount) using the flags of the SSE2 reference
# engine (target/refs/engine-sse2/build.log, the compile of public/crtlib.c), in the image that built it, then
# answers a corpus. No network.
#   experiments/text-parity/run.sh <corpus.bin> <answers.bin>
set -eu
ENGINE="${ENGINE:-$HOME/code/csjs/game/engine}"
HERE="$(cd "$(dirname "$0")" && pwd)"
IN="$(realpath "$1")"; OUT="$(realpath -m "$2")"
# A missing corpus would make docker create an empty root-owned folder in its place.
[ -f "$IN" ] || { echo "no corpus: $1" >&2; exit 2; }
mkdir -p "$(dirname "$OUT")"
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$ENGINE":/e:ro -v "$HERE":/w:ro \
  -v "$IN":/corpus.bin:ro -v "$(dirname "$OUT")":/out csrs-ref-build sh -c '
F="-mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math -m32 -O3 -march=pentium-m -mtune=core2 -fno-pie -fPIC -fno-semantic-interposition -fvisibility=hidden"
D="-DHAVE_TGMATH_H=1 -DHAVE_STRNCASECMP=1 -DHAVE_STRCASECMP=1 -DHAVE_STRCASESTR=1 -DHAVE_STRCHRNUL=1 -DHAVE_STRNLEN=1 -D_GNU_SOURCE=1"
I="-I/e/public -I/e/common -I/e/engine -I/e/pm_shared -I/e/3rdparty/library_suffix/include"
gcc $F $D $I -w -c -o /tmp/crtlib.o /e/public/crtlib.c &&
gcc $F -w -c -o /tmp/harness.o /w/harness.c &&
gcc -m32 -no-pie -o /tmp/harness /tmp/harness.o /tmp/crtlib.o -lm &&
/tmp/harness < /corpus.bin > /out/'"$(basename "$OUT")"
