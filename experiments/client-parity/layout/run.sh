#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Movement-structure layout: i386 (gcc -m32) and wasm32 (emcc 4.0.23), each against the engine
# headers (crates/csrs-spy/layout/layout.c) and the client's headers (layout-client.c). Prints
# "name i386-engine wasm32-engine i386-client wasm32-client" and the rows that differ.
set -eu
cd "$(dirname "$0")"; L="$(cd ../../../crates/csrs-spy/layout && pwd)"
E="${ENGINE:-$HOME/code/csjs/game/engine}"; C="${CLIENT:-$HOME/code/csjs/game/cs16-client}"
EMSDK=emscripten/emsdk:4.0.23@sha256:86537645c51e44899812d29820ee3b64b96c321ebb2aba4416a04ceeb1bcde62
EINC="-I/e/common -I/e/engine -I/e/pm_shared -I/e/public -I/e/engine/common -I/e/3rdparty/library_suffix/include"
CINC="-I/c/common -I/c/engine -I/c/pm_shared -I/c/public -I/c/cl_dll -I/c/dlls -I/c/game_shared"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
asm() { awk '/^layout:/{f=1;next} f&&/\.long/{print $2} f&&/\.size/{exit}'; }
ir() { grep "@layout" | grep -o -E "i32 [0-9]+" | awk '{print $2}'; }
run() { docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e EM_CACHE=/tmp/emcache \
  -v "$L:/l:ro" -v "$PWD:/w:ro" -v "$E:/e:ro" -v "$C:/c:ro" -w /tmp "$@"; }
run csrs-rust-i686 sh -c "gcc -m32 $EINC -w -S -o - /l/layout.c" | asm > "$T/ie"
run "$EMSDK" sh -c "emcc $EINC -w -S -emit-llvm -o - /l/layout.c" | ir > "$T/we"
run csrs-rust-i686 sh -c "gcc -m32 -x c $CINC -w -S -o - /w/layout-client.c" | asm > "$T/ic"
run "$EMSDK" sh -c "emcc -x c $CINC -w -S -emit-llvm -o - /w/layout-client.c" | ir > "$T/wc"
# join the client columns onto the engine rows by name
paste -d' ' "$L/names.txt" "$T/ie" "$T/we" > "$T/eng"
paste -d' ' names-client.txt "$T/ic" "$T/wc" > "$T/cli"
awk 'NR==FNR{c[$1" "FNR]=$2" "$3; next} {print}' "$T/cli" "$T/eng" > /dev/null
python3 -I - "$T/eng" "$T/cli" <<'PY'
import sys
eng=[l.split() for l in open(sys.argv[1]) if l.strip()]
cli=[l.split() for l in open(sys.argv[2]) if l.strip()]
ci=0; rows=0; diffs=0
for n,ie,we in eng:
    ic=wc='-'
    if ci<len(cli) and cli[ci][0]==n: ic,wc=cli[ci][1],cli[ci][2]; ci+=1
    rows+=1
    vals={v for v in (ie,we,ic,wc) if v!='-'}
    if len(vals)>1: diffs+=1; print('DIFF',n,ie,we,ic,wc)
print(f'{rows} rows (engine headers), {ci} with the client headers too; {diffs} rows differ')
PY
