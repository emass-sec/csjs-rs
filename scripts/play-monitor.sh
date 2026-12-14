#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Live diagnostics for a manual play session on the Rust server (S4 M3): follows the server container's log and
# prints a condensed, timestamped view in a second terminal while you play.
#   ALERT  a fail-stop (an engine slot the adapter does not implement, a world query that failed, a playermove or
#          studio callback that is missing: every such message ends in "stopping"), a panic, or the server's own error
#   ERROR  an engine console error that does not stop the server (C's `S_ERROR` lines, such as a refused
#          `ClientCommand`)
#   GAP    a status interval whose longest frame gap was GAP_MS or more (the server runs fixed-rate frames; a gap is
#          a stall a player feels)
#   HIT    each hit as the game logs it (`attacked ... (damage ..)`; needs mp_logdetail, which SERVER=rust
#          play-local.sh sets to 3); KILL each kill and suicide
#   OBJ    bomb and hostage events (picked up, dropped, planted, defusing, defused, hostage touched, rescued, killed)
#   ROUND  each round start and end; TEAM joins, leaves and drops
#   STATUS every STATUS_S seconds: server time, frames, longest gap, and each client's state and origin
#   RES    every RES_S seconds: the server container's CPU and memory (docker stats) and the host's available memory
#   MARK   an anomaly you marked with scripts/play-mark.sh, with its note
# Prediction corrections are the client's: they show in the browser, not here (type `developer 1; cl_showerror 1`
# in the game console: red "prediction error: N units" lines at the top left; see the playtest notes in
# docs/s4-results.md).
# Everything printed is also appended to private/play-monitor.log. When the container stops, its exit code and the
# log's last lines are printed (exit 134 is a fail-stop's SIGABRT); the monitor then waits for the next server (a new
# container of that name, as the next play-local.sh run starts it) and follows it, under a SESSION line.
#
# Usage: scripts/play-monitor.sh [container]        (default csrs-play-server, as SERVER=rust scripts/play-local.sh starts it)
# Env: GAP_MS (default 100), STATUS_S (default 10), RES_S (default 10), MONITOR_LOG (default
# private/play-monitor.log). Read-only: it never stops or changes the server. Needs gawk.
C="${1:-csrs-play-server}"
GAP_MS="${GAP_MS:-100}"; STATUS_S="${STATUS_S:-10}"; RES_S="${RES_S:-10}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MARKS="$ROOT/private/play-marks.log"; LOG="${MONITOR_LOG:-$ROOT/private/play-monitor.log}"
mkdir -p "$ROOT/private"; touch "$MARKS"
echo "$(date +%H:%M:%S) monitoring $C (GAP_MS=$GAP_MS, STATUS_S=$STATUS_S, RES_S=$RES_S); marks: scripts/play-mark.sh; Ctrl-C stops the monitor only" | tee -a "$LOG"
resources() {
  while docker inspect -f '{{.State.Running}}' "$C" 2>/dev/null | grep -q true; do
    s="$(timeout 10 docker stats --no-stream --format '{{.CPUPerc}} {{.MemUsage}}' "$C" 2>/dev/null)"
    avail="$(awk '/^MemAvailable:/ { printf "%d", $2 / 1024 }' /proc/meminfo)"
    echo "RES cpu ${s:-?} | host available ${avail} MB"
    sleep "$RES_S"
  done
}
LAST=""
while :; do
  # The next session: a running container of that name that is not the one just followed.
  waited=""
  while :; do
    ID="$(docker inspect -f '{{.Id}} {{.State.Running}}' "$C" 2>/dev/null || true)"
    case "$ID" in *" true") [ "${ID% true}" != "$LAST" ] && break ;; esac
    [ -n "$waited" ] || { echo "$(date +%H:%M:%S) waiting for a running container $C..."; waited=1; }
    sleep 2
  done
  LAST="${ID% true}"
  echo "$(date +%H:%M:%S) SESSION container ${LAST%"${LAST#????????????}"} started $(docker inspect -f '{{.State.StartedAt}}' "$C" 2>/dev/null)" | tee -a "$LOG"
  {
    resources & R=$!
    tail -n0 -F "$MARKS" 2>/dev/null & T=$!
    docker logs -f "$C" 2>&1
    kill "$R" "$T" 2>/dev/null
  } | awk -v gap="$GAP_MS" -v every="$STATUS_S" -v out="$LOG" '
  function stamp() { return strftime("%H:%M:%S") }
  function say(tag, msg,   l) { l = sprintf("%s %-6s %s", stamp(), tag, msg); print l; fflush(); print l >> out; fflush(out) }
  /^MARK / { s = $0; sub(/^MARK /, "", s); say("MARK", s); next }
  /^RES / { s = $0; sub(/^RES /, "", s); say("RES", s); next }
  /stopping|panicked|^csrs-server: / && !/listening on/ { say("ALERT", $0); next }
  /^engine: Error: / { s = $0; sub(/^engine: /, "", s); say("ERROR", s); next }
  /^t [0-9.]+ sv\.time/ {
    t = $2; g = $8 + 0
    cl = $0; sub(/.*clients \[/, "", cl); sub(/\]$/, "", cl)
    gsub(/ vel [-0-9]+ [-0-9]+ [-0-9]+ lastcmd fwd [-0-9.]+ side [-0-9.]+/, "", cl)
    gsub(/ origin/, " @", cl)
    if (g >= gap) say("GAP", sprintf("t %s: longest frame gap %.1f ms (frames %s)", t, g, $6))
    if (t - last >= every || last == "") { last = t; say("STATUS", sprintf("t %s sv %s frames %s gap %.1f ms | %s", t, $4, $6, g, cl == "" ? "no clients" : cl)) }
    next
  }
  / attacked / { s = $0; sub(/^engine: /, "", s); gsub(/<[^>]*>/, "", s); gsub(/ \(damage_armor "[0-9]+"\)| \(armor "[0-9]+"\)/, "", s); say("HIT", s); next }
  / killed | committed suicide / { s = $0; sub(/^engine: /, "", s); gsub(/<[^>]*>/, "", s); say("KILL", s); next }
  /triggered "(Got_The_Bomb|Dropped_The_Bomb|Spawned_With_The_Bomb|Planted_The_Bomb|Begin_Bomb_Defuse_With(out)?_Kit|Defused_The_Bomb|Touched_A_Hostage|Rescued_A_Hostage|Killed_A_Hostage)"/ { s = $0; sub(/^engine: /, "", s); gsub(/<[^>]*>/, "", s); say("OBJ", s); next }
  /triggered "(Round_Start|Round_End|CTs_Win|Terrorists_Win|Round_Draw|Target_Saved|Target_Bombed|Bomb_Defused|Hostages_Not_Rescued|All_Hostages_Rescued|VIP_Escaped|VIP_Assassinated)"/ { s = $0; sub(/^engine: /, "", s); say("ROUND", s); next }
  /joined team|disconnected|entered the game| dropped: / { s = $0; sub(/^engine: /, "", s); gsub(/<[0-9]+><[^>]*>/, "", s); gsub(/<>/, "", s); say("TEAM", s); next }
  /^duel |^nudge / { say("DIAG", $0); next }
  '
  {
    echo "$(date +%H:%M:%S) log ended: $(docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' "$C" 2>/dev/null || echo 'container gone')"
    docker logs --tail 15 "$C" 2>&1 | grep -v '^t [0-9.]* sv\.time' | tail -8
  } | tee -a "$LOG"
done
