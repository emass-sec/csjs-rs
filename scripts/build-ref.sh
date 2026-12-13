#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds a reference variant of ReGameDLL (cs_server.so) or of the Xash3D engine (xash) from the
# fork's unmodified source.
#   scripts/build-ref.sh regamedll|engine x87    same commands and flags as the server image (control)
#   scripts/build-ref.sh regamedll|engine sse2   the same, plus only the floating-point flags in SSE2_FLAGS
# The source (~/code/csjs/game/cs16-client or ~/code/csjs/game/engine; override with CS16 or ENGINE)
# is mounted read-only and copied inside the container to the path the server image used
# (/src/cs16, /src/engine), so paths match. Output, all gitignored: target/refs/<component>-<variant>/
# with the binary, flags.txt, the compile commands, the compiler's own assembly for the relevant
# source files (asm/, from the exact compile commands with -S; nothing is disassembled), build.log.
# Instrumented variants (S4 task 6a): PATCH=<file under refs/patches> applies that patch (patch -p1) to the
# container's copy before the build, never to the reference tree; TAG=<name> names the output
# (target/refs/<component>-<variant>-<tag>). Example: PATCH=refs/patches/engine-rngtrace.patch TAG=rngtrace.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
COMP="${1:?component: regamedll}"; VARIANT="${2:?variant: x87 or sse2}"
case "$COMP" in
  regamedll) SRC="${CS16:-$HOME/code/csjs/game/cs16-client}" ;;
  engine) SRC="${ENGINE:-$HOME/code/csjs/game/engine}" ;;
  *) echo "component: regamedll or engine" >&2; exit 2 ;;
esac
SSE2_FLAGS="-mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math"
# ReGameDLL stamps the build time into a version string with plain `date`
# (regamedll/version/appversion.sh:121-124). A `date` wrapper in the container returns this fixed
# time instead (default: the server image's build, 2026-11-28 11:31:28 UTC), so builds are
# reproducible and the x87 control can match the image byte for byte. Nothing else is affected.
BUILD_EPOCH="${BUILD_EPOCH:-1795865488}"
case "$VARIANT" in
  x87)  EXTRA="" ;;
  sse2) EXTRA="$SSE2_FLAGS" ;;
  *) echo "variant: x87 or sse2" >&2; exit 2 ;;
esac
OUT="$ROOT/target/refs/$COMP-$VARIANT${TAG:+-$TAG}"
PATCHREL=""
if [ -n "${PATCH:-}" ]; then
  [ -n "${TAG:-}" ] || { echo "PATCH needs TAG (patched builds never take a plain reference name)" >&2; exit 2; }
  PATCHREL="$(realpath --relative-to="$ROOT/refs" "$PATCH")"
  case "$PATCHREL" in ../*) echo "PATCH must be under refs/" >&2; exit 2 ;; esac
fi
rm -rf "$OUT"; mkdir -p "$OUT"
docker image inspect csrs-ref-build >/dev/null 2>&1 || docker build -q -t csrs-ref-build -f "$ROOT/refs/build-image.Dockerfile" "$ROOT/refs"
if [ "$COMP" = engine ]; then
# The engine stage of the fork's server/Dockerfile (lines 8-20): waf release build, dedicated,
# WebSocket listener. Waf adds $CFLAGS from the environment at configure time (checked in the -v log).
docker run --rm --network none --memory 4g -u "$(id -u):$(id -g)" -e HOME=/tmp -e EXTRA="$EXTRA" -e VARIANT="$VARIANT" \
  -e PATCHREL="$PATCHREL" \
  --tmpfs /src:exec,mode=1777,size=6g -v "$SRC":/ref:ro -v "$OUT":/out -v "$ROOT/refs":/refs:ro csrs-ref-build sh -c '
set -eu
cp -a /ref /src/engine && cd /src/engine
if [ -n "$PATCHREL" ]; then patch -p1 --forward < "/refs/$PATCHREL" > /out/patch.log; echo "patch=$PATCHREL" > /out/patch.txt; fi
export XASH_BUILD_COMMIT_DATE="2026-08-12 13:40:39 +0500"
{
  echo "variant=$VARIANT"; echo "extra_flags=$EXTRA"; gcc --version | head -1
  printf "FLT_EVAL_METHOD (C, -m32 -O3 -march=pentium-m -mtune=core2 %s): " "$EXTRA"; gcc -m32 -O3 -march=pentium-m -mtune=core2 $EXTRA -dM -E -x c /dev/null | grep -o "__FLT_EVAL_METHOD__ [0-9-]*"
  printf "fpmath: "; gcc -m32 -O3 -march=pentium-m $EXTRA -Q --help=target 2>/dev/null | grep -E "^ +-mfpmath=" | tr -s " "
} > /out/flags.txt
if [ -n "$EXTRA" ]; then export CFLAGS="$EXTRA" CXXFLAGS="$EXTRA"; fi
PKG_CONFIG_LIBDIR=/usr/lib/i386-linux-gnu/pkgconfig:/usr/share/pkgconfig ./waf configure -T release -4 --dedicated --enable-websocket > /out/build.log 2>&1
./waf build -v >> /out/build.log 2>&1
cp build/engine/xash /out/xash
python3 /refs/waf-asm.py /out/build.log /src/engine/build /out
'
sha256sum "$OUT/xash" | sed "s#  .*#  xash#" > "$OUT/sha256.txt"
cat "$OUT/flags.txt" "$OUT/sha256.txt"
exit 0
fi
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e EXTRA="$EXTRA" -e VARIANT="$VARIANT" -e BUILD_EPOCH="$BUILD_EPOCH" \
  --tmpfs /src:exec,mode=1777,size=6g -v "$SRC":/ref:ro -v "$OUT":/out csrs-ref-build sh -c '
set -eu
mkdir -p /tmp/shim && printf "#!/bin/sh\nexec /bin/date -u -d @%s \"\$@\"\n" "$BUILD_EPOCH" > /tmp/shim/date && chmod +x /tmp/shim/date
export PATH=/tmp/shim:$PATH
cp -a /ref /src/cs16 && cd /src/cs16
{
  echo "variant=$VARIANT"
  echo "extra_flags=$EXTRA"
  echo "build_time=$(date "+%H:%M:%S %b %d %Y") (fixed, BUILD_EPOCH=$BUILD_EPOCH)"
  gcc --version | head -1
  dpkg-query -W -f="\${Package}=\${Version}\n" gcc-12 g++-12 libc6-dev-i386 lib32stdc++-12-dev 2>/dev/null || true
  printf "FLT_EVAL_METHOD (C++, -m32 -O3 -msse3 %s): " "$EXTRA"
  g++ -m32 -O3 -msse3 $EXTRA -dM -E -x c++ /dev/null | grep -o "__FLT_EVAL_METHOD__ [0-9-]*"
  printf "fpmath: "; g++ -m32 -O3 -msse3 $EXTRA -Q --help=target 2>/dev/null | grep -E "^ +-mfpmath=" | tr -s " "
  printf "fp-contract: "; g++ -m32 -O3 -msse3 $EXTRA -Q --help=optimizers 2>/dev/null | grep -E "^ +-ffp-contract=" | tr -s " "
} > /out/flags.txt
cmake -S . -B build -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/tmp/inst \
  "-DCMAKE_C_FLAGS=-m32 $EXTRA" "-DCMAKE_CXX_FLAGS=-m32 $EXTRA" -DCMAKE_SHARED_LINKER_FLAGS=-m32 \
  -DBUILD_CLIENT=OFF -DBUILD_MAINUI=OFF -DBUILD_SERVER=ON -DBUILD_BOTS=OFF \
  -DCMAKE_EXPORT_COMPILE_COMMANDS=ON > /out/build.log 2>&1
cmake --build build --parallel "$(nproc)" >> /out/build.log 2>&1
cmake --install build >> /out/build.log 2>&1
cp /tmp/inst/cstrike/dlls/cs*.so /out/cs_server.so
cp build/compile_commands.json /out/
# The compiler'"'"'s assembly for each ReGameDLL file: the exact compile command, with -S.
python3 - <<PY
import json, os, shlex, subprocess
cmds = json.load(open("build/compile_commands.json"))
n = 0
for c in cmds:
    f = c["file"]
    if "/ReGameDLL_CS/" not in f: continue
    a = shlex.split(c["command"])
    i = a.index("-o"); del a[i:i+2]
    if "-c" in a: a.remove("-c")
    rel = f.split("/ReGameDLL_CS/regamedll/")[-1]
    out = "/out/asm/" + rel + ".s"
    os.makedirs(os.path.dirname(out), exist_ok=True)
    subprocess.run(a + ["-S", "-o", out], cwd=c["directory"], check=True)
    n += 1
print(n, "assembly files", file=open("/out/flags.txt", "a"))
PY
'
sha256sum "$OUT/cs_server.so" | sed "s#  .*#  cs_server.so#" > "$OUT/sha256.txt"
cat "$OUT/flags.txt" "$OUT/sha256.txt"
