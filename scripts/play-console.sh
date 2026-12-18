#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# A command to the Rust server of the running play session (S4 PT phase 2; SERVER=rust scripts/play-local.sh): appends
# it to the session's console file, which csrs-server reads four times a second (`--console`). The server echoes
# each command in its log as `console: ...` (scripts/play-monitor.sh shows the log).
#   scripts/play-console.sh trace on                 the game adapter's call trace to the server log
#   scripts/play-console.sh trace filter TraceLine,EmitSound    only calls whose name contains a part (off: all)
#   scripts/play-console.sh trace off
#   scripts/play-console.sh mark "rubber-banding near B doors"  a marker in the log, the metrics and the recording
#   scripts/play-console.sh status                   a status line now
# Usage: scripts/play-console.sh <command...>      Env: RUN_DIR (default private/play-logs/latest)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIR="${RUN_DIR:-$ROOT/private/play-logs/latest}"
[ -n "$*" ] || { echo "usage: $0 <command...>" >&2; exit 2; }
[ -f "$DIR/console.txt" ] || { echo "no console file in $DIR (is a SERVER=rust play-local.sh session running?)" >&2; exit 1; }
printf '%s\n' "$*" >> "$DIR/console.txt"
echo "sent: $*"
