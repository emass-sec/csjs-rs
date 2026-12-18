#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 6e (the 6d-6 question, against C): a head aim (24 units above the origin, from the eye) at a standing
# counter-terrorist turned to set yaws relative to the shooter, on the Rust server or the C reference (SERVER=c),
# through e2e/s4/combat.sh's session (de_dust2, three probes, mp_friendlyfire 1: a teammate's hit is reduced, so the
# victim survives two head hits). WEAPON=usp: the victim keeps its USP (the pistol pose); WEAPON=m4a1: it buys one
# at 8 s (the rifle pose). The facings come in windows of 6 s: the victim turns at the window's start, the shooter
# (an M4A1, bought at 8 s) taps attack once or twice in the middle (single shots, 0.05 s presses). The yaws the
# in-process map (crates/csrs-gamedll/tests/head_aim.rs) found missing come first, with two taps; then the ones it
# found hitting the head, one tap each.
# e2e/s4/head-aim-summary.py <run dir> classifies each window (head, body, none) from what the victim received.
# The probes set TCP_NODELAY (S4-R R8, D40): with Nagle, a probe's commands leave only when the server's next packet
# acknowledges them, which ties their phase to the server's send timing (E20). Unlike the browser, whose commands
# arrive at any phase. PROBE_ARGS="" restores Nagle. Compare outcomes over repeated runs (e2e/s4r/r8-matrix.sh),
# not single runs: the pose after the round restart depends on that phase on either server.
#
# Usage: GAME_DATA=<game-data root> [SERVER=rust|c] [WEAPON=usp|m4a1] [PROBE_ARGS=--nodelay] e2e/s4/head-aim.sh <run>
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WEAPON="${WEAPON:-usp}"
case "$WEAPON" in
  usp)  MISS="90 135 270 315"; HIT="0 180"; BUYV="" ;;
  m4a1) MISS="0 90 135 180"; HIT="45 225"; BUYV="--cmd-at 8:m4a1" ;;
  *) echo "WEAPON: usp or m4a1" >&2; exit 2 ;;
esac
FACE=""; ATT=""; W=14; SCHEDULE=""
for y in $MISS; do
  FACE="$FACE --face $y:$W"; ATT="$ATT --attack $((W + 2)).5:$((W + 2)).55 --attack $((W + 3)).5:$((W + 3)).55"
  SCHEDULE="$SCHEDULE $W:$y:2"; W=$((W + 6))
done
for y in $HIT; do
  FACE="$FACE --face $y:$W"; ATT="$ATT --attack $((W + 3)).0:$((W + 3)).05"
  SCHEDULE="$SCHEDULE $W:$y:1"; W=$((W + 6))
done
mkdir -p "$ROOT/private/s6d"
export VICTIM_ARGS="$BUYV$FACE"
export SHOOTER_ARGS="--aim head $ATT"
export SECONDS_RUN="$((W + 6))"
export PROBE_ARGS="${PROBE_ARGS---nodelay}"
"$ROOT/e2e/s4/combat.sh" "$RUN"
printf 'weapon=%s\nschedule=%s\n' "$WEAPON" "$SCHEDULE" >> "$ROOT/private/s6d/$RUN/reference.txt"
python3 "$ROOT/e2e/s4/head-aim-summary.py" "$ROOT/private/s6d/$RUN"
