#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Needs the engine source read-only at ENGINE (default ~/code/csjs/game/engine).
# clang, i386 libc headers and wasi-libc are installed inside the container only.
set -e
ENGINE="${ENGINE:-$HOME/code/csjs/game/engine}"
docker run --rm -v "$PWD":/w:ro -v "$ENGINE":/e:ro -w /tmp rust:1-bookworm sh -c '
  apt-get update -qq >/dev/null && apt-get install -y -qq clang libc6-dev-i386 wasi-libc >/dev/null 2>&1
  INC="-I/e/common -I/e/engine -I/e/pm_shared -I/e/public -I/e/engine/common -I/e/3rdparty/library_suffix/include"
  for t in i386-linux-gnu x86_64-linux-gnu wasm32-wasi; do
    extra=""; [ "$t" = wasm32-wasi ] && extra="-nostdinc -isystem $(clang -print-resource-dir)/include -isystem /usr/include/wasm32-wasi"
    [ "$t" = i386-linux-gnu ] && extra="-m32"
    clang --target=$t $extra $INC -w -S -emit-llvm -o $t.ll /w/layout.c
    grep "@layout" $t.ll | grep -o -E "i(32|64) [0-9]+" | awk "{print \$2}" > $t.txt
  done
  printf "%-38s %8s %8s %8s\n" field i386 x86_64 wasm32
  paste -d" " /w/names.txt i386-linux-gnu.txt x86_64-linux-gnu.txt wasm32-wasi.txt | awk "{printf \"%-38s %8s %8s %8s%s\n\", \$1,\$2,\$3,\$4, (\$2!=\$4?\"   <- i386 != wasm32\":\"\")}"'
