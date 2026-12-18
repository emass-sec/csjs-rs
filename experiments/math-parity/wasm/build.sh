#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the wasm side of math-parity with the client's Emscripten version (game/client/Dockerfile:
# emscripten/emsdk:4.0.23), pinned by digest. Offline. Output: target/s2/math/wasm/exhaust.{js,wasm}.
# Arm's C gets -D renames here: musl's math.h has no macro tricks that break them (glibc's does).
set -eu
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
IMG=emscripten/emsdk:4.0.23@sha256:86537645c51e44899812d29820ee3b64b96c321ebb2aba4416a04ceeb1bcde62
OUT="$ROOT/target/s2/math/wasm"; mkdir -p "$OUT"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e EM_CACHE=/tmp/emcache \
  -v "$ROOT/experiments/math-parity/wasm:/w:ro" -v "$ROOT/target/ext/aor:/aor:ro" -v "$OUT:/o" "$IMG" sh -c '
set -e; M=/aor/math; S=$M/scalar
R="-Dsinf=aor_sinf -Dcosf=aor_cosf -Dsincosf=aor_sincosf -Dpowf=aor_powf -Dacosf=aor_acosf -Datan2f=aor_atan2f -DUSE_GLIBC_ABI=0"
F="ha/sinf.c ha/cosf.c ha/sincosf.c sincosf_data.c ha/powf.c ha/powf_log2_data.c ha/exp2f_data.c pa/acosf.c pa/asinf_data.c pa/atan2f.c pa/atanf_data.c math_errf.c"
cd /tmp; objs=""
for f in $F; do o=$(echo $f | tr / _ | sed s/.c$/.o/); emcc -std=c99 -O2 -ffp-contract=off -fno-fast-math -fno-builtin -DWANT_EXPERIMENTAL_MATH=1 $R -I$M -I$M/include -I$S -c $S/$f -o $o; objs="$objs $o"; done
emcc -O2 -ffp-contract=off -fno-fast-math -fno-builtin -c /w/exhaust.c -o exhaust.o
emcc -O2 exhaust.o $objs -sNODERAWFS=1 -sALLOW_MEMORY_GROWTH=1 -sEXIT_RUNTIME=1 -o /o/exhaust.js
emcc --version | head -1 > /o/emcc-version.txt'
ls -la "$OUT"
