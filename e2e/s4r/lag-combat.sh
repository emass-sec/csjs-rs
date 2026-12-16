#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R3: moving-target combat with simulated latency, the same session against C (SERVER=c) or Rust, built on
# e2e/s4/combat.sh (de_dust2, three headless clients through the capture proxy, mp_friendlyfire 1):
#   victim   faces the nearest player (the shooter) and strafes across its line of sight (csrs-probe --face 0 --strafe:
#            right for 1 s, left for 1 s, standing for 1 s);
#   shooter  buys an M4A1, and three boxes of ammunition at the start of each round, aims at the victim's body as an
#            interpolating client draws it (csrs-probe --aim body --interp INTERP, which also sends lerp_msec INTERP) and
#            taps attack (0.2 s every 0.5 s, TAPS taps) from 12 s into each of ROUNDS rounds.
# Latency: the proxy holds every client's traffic RTT/2 ms in each direction (csrs-capture --delay-ms), so each client's
# simulated round trip is RTT ms on top of the real one (under 1 ms here). One-way delay and round trip are different
# numbers: RTT=100 is 50 ms to the server plus 50 ms back. The server's rewind uses its own measure of the round trip
# (cl->latency, the mean ping of acknowledged frames) plus the client's lerp_msec.
# Lag compensation: UNLAG=1 (sv_unlag 1, the default) or UNLAG=0 (the negative control: with latency, a client that
# aims where it sees a moving target should miss more without the rewind).
# Rust also writes the move log (movelog.jsonl), whose rewind counters check every put-back bit for bit.
# Usage: GAME_DATA=<root> [SERVER=rust|c] [RTT=0] [UNLAG=1] [INTERP=100] [ROUNDS=7] e2e/s4r/lag-combat.sh <run>
# Output: private/s6d/<run>/ (combat.sh's files, plus lag.txt with these settings). Analysis: e2e/s4r/lag-hits.py.
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
RTT="${RTT:-0}"; UNLAG="${UNLAG:-1}"; INTERP="${INTERP:-100}"; ROUNDS="${ROUNDS:-7}"; TAPS="${TAPS:-12}"
# A round lasts mp_roundtime 1 (60 s, ReGameDLL's minimum) plus mp_round_restart_delay 2.
PERIOD=62
UP=$((RTT / 2)); DOWN=$((RTT - UP))
# The victim dies at about its ninth hit (teammate damage), about ten shots a round: seven rounds give at least 50
# shots at it alive.
BUYS=$(awk -v r="$ROUNDS" -v p="$PERIOD" 'BEGIN { for (w = 0; w < r; w++) for (k = 0; k < 3; k++) printf " --cmd-at %.1f:buyammo1", 9 + w * p + k * 0.5 }')
ATT=$(awk -v r="$ROUNDS" -v n="$TAPS" -v p="$PERIOD" 'BEGIN { for (w = 0; w < r; w++) for (k = 0; k < n; k++) { t = 12 + w * p + k * 0.5; printf " --attack %.1f:%.1f", t, t + 0.2 } }')
# mp_autokick 0: the shooter kills its teammate once a round, and ReGameDLL kicks at the third team kill.
CVARS="sv_unlag=$UNLAG mp_autokick=0 mp_round_restart_delay=2"
SERVER_ARGS="--movelog /out/movelog.jsonl $(for c in $CVARS; do printf -- '--cvar %s ' "$c"; done)"
C_ARGS="$(for c in $CVARS; do printf '+%s %s ' "${c%%=*}" "${c#*=}"; done)"
export SERVER_ARGS C_ARGS
export PROXY_ARGS="--delay-ms $UP,$DOWN"
export VICTIM_ARGS="--face 0 --strafe"
export SHOOTER_ARGS="$BUYS --aim body --interp $INTERP$ATT"
export SECONDS_RUN=$((12 + (ROUNDS - 1) * PERIOD + TAPS / 2 + 12))
"$ROOT/e2e/s4/combat.sh" "$RUN"
printf 'rtt_ms=%s\ndelay_to_server_ms=%s\ndelay_to_client_ms=%s\nsv_unlag=%s\ninterp_ms=%s\nrounds=%s\ntaps=%s\nperiod_s=%s\n' \
  "$RTT" "$UP" "$DOWN" "$UNLAG" "$INTERP" "$ROUNDS" "$TAPS" "$PERIOD" > "$ROOT/private/s6d/$RUN/lag.txt"
