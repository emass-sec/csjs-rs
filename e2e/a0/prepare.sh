#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copies the built browser client (default: the a0-loader clone in private/csjs-fork)
# into the gitignored work/ folder and adds one line to the COPY: a test hook that
# hands the Emscripten module to the page (used to trace file opens for A0.7 and to
# run console commands). Reuses the Playwright driver from the A0.0 probe.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CLIENT="${CLIENT:-$ROOT/private/csjs-fork/game/client}"
WORK="$HERE/work"
rm -rf "$WORK/client" "$WORK/zipjs"
mkdir -p "$WORK"
cp -rL "$CLIENT/dist" "$WORK/client"
cp -rL "$CLIENT/node_modules/@zip.js/zip.js" "$WORK/zipjs"
anchor='report({ phase: "preparing-filesystem", loadedBytes: 0, totalBytes: 0 });'
[ "$(grep -cF "$anchor" "$WORK/client/client.js")" = 1 ]
sed -i "s|$anchor|globalThis.__csrsOnModule?.(module); /* e2e hook */ $anchor|" "$WORK/client/client.js"
grep -c '__csrsOnModule' "$WORK/client/client.js"
if [ ! -d "$WORK/node_modules/playwright" ]; then
  PROBE="$ROOT/experiments/a0-signon-timeout/work/node_modules"
  if [ -d "$PROBE/playwright" ]; then cp -r "$PROBE" "$WORK/node_modules"
  else docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -v "$WORK:/work" -w /work \
    mcr.microsoft.com/playwright:v1.65.1-noble npm install --no-save --no-audit --no-fund playwright@1.65.1 >/dev/null; fi
fi
echo "prepared $WORK"
