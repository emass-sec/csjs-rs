#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Measures the i386 layout in layout.c against the engine headers (read-only mount of
# ENGINE, default ~/code/csjs/game/engine). clang and i386 libc headers are installed
# inside the throwaway container only (same method as experiments/abi-layout).
set -e
cd "$(dirname "$0")"
ENGINE="${ENGINE:-$HOME/code/csjs/game/engine}"
docker run --rm -v "$PWD":/w:ro -v "$ENGINE":/e:ro -w /tmp rust:1-bookworm sh -c '
  apt-get update -qq >/dev/null && apt-get install -y -qq clang libc6-dev-i386 >/dev/null 2>&1
  INC="-I/e/common -I/e/engine -I/e/pm_shared -I/e/public -I/e/engine/common -I/e/3rdparty/library_suffix/include"
  clang --target=i386-linux-gnu -m32 $INC -w -S -emit-llvm -o l.ll /w/layout.c
  grep "@layout" l.ll | grep -o -E "i32 [0-9]+" | awk "{print \$2}" > v.txt
  paste -d" " /w/names.txt v.txt'
