#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Mark a gameplay anomaly during a manual play session (S4 M3). Run it in another terminal, the moment you see
# something wrong, with a short note:
#   scripts/play-mark.sh "rubber-banding near B doors"
# It records, with the wall-clock time to the millisecond: the note, the server's latest status line (server time,
# frames, longest frame gap, each client), and the container's state; and keeps the last LINES lines of the server
# log as they were then (private/play-marks/<time>.log), so the moment can be found again in a long session.
# The mark goes to private/play-marks.log, which scripts/play-monitor.sh shows live as a MARK line, and, for a
# SERVER=rust session, to the server's console (private/play-logs/latest/console.txt).
# Usage: scripts/play-mark.sh [note...]   Env: LINES (default 400), CONTAINER (default csrs-play-server).
C="${CONTAINER:-csrs-play-server}"; LINES="${LINES:-400}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NOTE="${*:-(no note)}"
NOW="$(date +%H:%M:%S.%3N)"; FILE="$(date +%Y%m%d-%H%M%S-%3N)"
mkdir -p "$ROOT/private/play-marks"
SNAP="$ROOT/private/play-marks/$FILE.log"
timeout 10 docker logs --tail "$LINES" "$C" > "$SNAP" 2>&1 || true
STATUS="$(grep '^t [0-9.]* sv\.time' "$SNAP" | tail -1 | sed 's/ clients \[.*//')"
STATE="$(timeout 10 docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' "$C" 2>/dev/null || echo 'container gone')"
LINE="MARK $NOW \"$NOTE\" | server ${STATUS:-no status line} | $STATE | log: private/play-marks/$FILE.log"
echo "$LINE" >> "$ROOT/private/play-marks.log"
echo "$LINE"
# The Rust server's console as well (S4 PT phase 2): the mark goes into its log, metrics and recording with the
# server's own time.
[ -f "$ROOT/private/play-logs/latest/console.txt" ] && printf 'mark %s\n' "$NOTE" >> "$ROOT/private/play-logs/latest/console.txt" || true
