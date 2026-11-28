#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copies the already-built CSJS browser client (read-only reference) into the
# gitignored work/ folder, applies the one-line probe patch to the COPY, and
# installs the Playwright driver package inside a throwaway container.
# ~/code/csjs is only read, never written.
set -e
CSJS="${CSJS:-$HOME/code/csjs}"
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$HERE/work"
rm -rf "$WORK/client" "$WORK/zipjs"
mkdir -p "$WORK"
cp -rL "$CSJS/game/client/dist" "$WORK/client"
cp -rL "$CSJS/game/client/node_modules/@zip.js/zip.js" "$WORK/zipjs"
# The probe patch: pass a page-defined onMapResources hook into the Emscripten
# Module options (Emscripten copies options onto Module, where the engine's
# CL_PrepareBrowserAssets looks for Module.onMapResources).
grep -q 'noInitialRun: true,$' "$WORK/client/client.js"
sed -i 's|noInitialRun: true,$|noInitialRun: true, onMapResources: globalThis.__probeOnMapResources, /* A0.0 probe */|' "$WORK/client/client.js"
grep -c '__probeOnMapResources' "$WORK/client/client.js"
docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -v "$WORK:/work" -w /work \
  mcr.microsoft.com/playwright:v1.65.1-noble npm install --no-save --no-audit --no-fund playwright@1.65.1 >/dev/null
echo "prepared $WORK"
