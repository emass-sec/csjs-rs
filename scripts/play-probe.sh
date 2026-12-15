#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# A second player for a manual play session (S4 PT phase 2: "a full round on de_dust2 with two players, you plus a
# probe or a second browser"). Run it in another terminal once scripts/play-local.sh is up:
#   scripts/play-probe.sh                   # joins the terrorists and walks (forward, turning, back, standing)
#   PROBE_TEAM=2 scripts/play-probe.sh      # the counter-terrorists instead
#   PROBE_MOVE=stand scripts/play-probe.sh  # stands where it spawns (an easy target for the blood check)
# It is csrs-probe (the headless client, over the same WebSocket as your browser) with Counter-Strike's team and class
# commands. It ends after PROBE_SECONDS (default 1800) or with Ctrl-C, which stops only this probe. Its messages go to the
# session's folder (private/play-logs/latest/probe-<name>.jsonl, .out), so the session report and the recording
# include it. With SERVER=rust the probe's traffic is in session.rec, and scripts/play-replay.sh replays it with yours.
# Env (optional): GAME_DATA, PROBE_NAME (default companion), PROBE_TEAM (1 terrorists, 2 counter-terrorists; default
# 1), PROBE_MOVE (walk or stand; default walk), PROBE_SECONDS (default 1800), SERVER_ADDR (default 127.0.0.1:27016),
# OUT_DIR (default private/play-logs/latest). The PROBE_ prefix matters: WSL sets NAME to the computer's name.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GAME_DATA="${GAME_DATA:-$HOME/code/csjs/website/public/game-data}"
NAME="${PROBE_NAME:-companion}"; TEAM="${PROBE_TEAM:-1}"; MOVE="${PROBE_MOVE:-walk}"; SECS="${PROBE_SECONDS:-1800}"
ADDR="${SERVER_ADDR:-127.0.0.1:27016}"
case "$TEAM" in 1|2) ;; *) echo "PROBE_TEAM must be 1 or 2" >&2; exit 2 ;; esac
case "$MOVE" in walk) WALK=--walk ;; stand) WALK="" ;; *) echo "PROBE_MOVE must be walk or stand" >&2; exit 2 ;; esac
"$ROOT/scripts/cargo.sh" build -q --release -p csrs-host --bin csrs-probe
OUT="${OUT_DIR:-$ROOT/private/play-logs/latest}"
[ -d "$OUT" ] || { echo "no session folder (private/play-logs/latest): start scripts/play-local.sh first" >&2; exit 1; }
echo "probe $NAME: team $TEAM, $MOVE, ${SECS} s, to $ADDR; log: ${OUT#"$ROOT"/}/probe-$NAME.jsonl"
# shellcheck disable=SC2086 # WALK is empty or one flag
exec "$ROOT/target/release/csrs-probe" --connect "$ADDR" --delta "$GAME_DATA/cstrike/delta.lst" --root "$GAME_DATA" \
  --seconds "$SECS" --name "$NAME" --out "$OUT/probe-$NAME.jsonl" --cmd "jointeam $TEAM" --cmd "joinclass 1" $WALK \
  2> "$OUT/probe-$NAME.out"
