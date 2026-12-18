#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Compiles probe.c with the defines, includes and target flags of engine/common/mod_bmodel.c in the
# SSE2 reference build (target/refs/engine-sse2/build.log), in the image that built the engine
# (csrs-ref-build), then runs it. The engine source is mounted read-only. No network.
set -eu
ENGINE="${ENGINE:-$HOME/code/csjs/game/engine}"
HERE="$(cd "$(dirname "$0")" && pwd)"
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$ENGINE":/e:ro -v "$HERE":/w:ro csrs-ref-build sh -c '
D="-DXASH_GAMEDIR=\"valve\" -DHAVE_LARGEFILE=1 -D_FILE_OFFSET_BITS=64 -DXASH_LOW_MEMORY=0 -DXASH_WEBSOCKET=1 \
-DHAVE_WEBSOCKETS=1 -DENGINE_DLL=1 -DXASH_REF_SOFT_ENABLED=1 -DXASH_REF_GL_ENABLED=1 -D_GNU_SOURCE=1 \
-DALLOCA_H=\\<alloca.h\\> -DHAVE_TGMATH_H=1 -DHAVE_STRNCASECMP=1 -DHAVE_STRCASECMP=1 -DHAVE_STRCASESTR=1 \
-DHAVE_STRCHRNUL=1 -DHAVE_STRNLEN=1 -DHAVE_LIBBACKTRACE=1 -DXASH_MBEDTLS -DXASH_ENABLE_MAIN=1 -DXASH_DEDICATED=1"
I="-I/e/engine/server -I/e/engine/client -I/e/engine/client/vgui -I/e/engine/common/soundlib -I/e/engine/platform \
-I/e/engine -I/e/engine/common -I/e/engine/common/imagelib -I/e/filesystem -I/e/public -I/e/common -I/e/pm_shared \
-I/e/3rdparty/library_suffix/include"
F="-mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math -m32 -O3 -march=pentium-m -mtune=core2"
eval gcc $F $D $I -w -o /tmp/probe /w/probe.c && /tmp/probe'
