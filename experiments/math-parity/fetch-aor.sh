#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Fetches Arm optimized-routines at the commit the experiment used, into the gitignored target/ext/aor.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
COMMIT=414526d7a12976a70f882082ed25d8c8752fea35
D="$ROOT/target/ext/aor"
[ -d "$D/.git" ] || git clone -q https://github.com/ARM-software/optimized-routines.git "$D"
git -C "$D" fetch -q origin "$COMMIT" 2>/dev/null || true
git -C "$D" checkout -q "$COMMIT"
git -C "$D" log -1 --format='%H %cs %s'
