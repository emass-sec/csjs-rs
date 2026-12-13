#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Live diagnostics for a manual play session on the Rust server (S4 M3): follows the server container's log and
# prints a condensed, timestamped view in a second terminal while you play.
#   ALERT  a fail-stop (an engine slot the adapter does not implement, a world query that failed, a playermove or
#          studio callback that is missing: every such message ends in "stopping"), a panic, or the server's own error
#   GAP    a status interval whose longest frame gap was GAP_MS or more (the server runs fixed-rate frames; a gap is
#          a stall a player feels)
#   KILL   each kill and suicide as the game logs it; ROUND each round end; TEAM joins, leaves and drops
#   STATUS every STATUS_S seconds: server time, frames, longest gap, and each client's state and origin
# When the container stops, its exit code and the log's last lines are printed.
#
# Usage: scripts/play-monitor.sh [container]        (default csrs-play-server, as SERVER=rust scripts/play-local.sh starts it)
# Env: GAP_MS (default 100), STATUS_S (default 10). Read-only: it never stops or changes the server. Needs gawk.
C="${1:-csrs-play-server}"
GAP_MS="${GAP_MS:-100}"; STATUS_S="${STATUS_S:-10}"
until docker inspect "$C" >/dev/null 2>&1; do echo "waiting for container $C..."; sleep 2; done
echo "monitoring $C (GAP_MS=$GAP_MS, STATUS_S=$STATUS_S); Ctrl-C stops the monitor only"
docker logs -f "$C" 2>&1 | awk -v gap="$GAP_MS" -v every="$STATUS_S" '
function stamp() { return strftime("%H:%M:%S") }
function say(tag, msg) { printf "%s %-6s %s\n", stamp(), tag, msg; fflush() }
/stopping|panicked|^csrs-server: / && !/listening on/ { say("ALERT", $0); next }
/^t [0-9.]+ sv\.time/ {
  t = $2; g = $8 + 0
  cl = $0; sub(/.*clients \[/, "", cl); sub(/\]$/, "", cl)
  gsub(/ vel [-0-9]+ [-0-9]+ [-0-9]+ lastcmd fwd [-0-9.]+ side [-0-9.]+/, "", cl)
  gsub(/ origin/, " @", cl)
  if (g >= gap) say("GAP", sprintf("t %s: longest frame gap %.1f ms (frames %s)", t, g, $6))
  if (t - last >= every || last == "") { last = t; say("STATUS", sprintf("t %s sv %s frames %s gap %.1f ms | %s", t, $4, $6, g, cl == "" ? "no clients" : cl)) }
  next
}
/ killed | committed suicide / { s = $0; sub(/^engine: /, "", s); gsub(/<[^>]*>/, "", s); say("KILL", s); next }
/triggered "(CTs_Win|Terrorists_Win|Round_Draw|Target_Saved|Target_Bombed|Bomb_Defused|Hostages_Not_Rescued|All_Hostages_Rescued|VIP_Escaped|VIP_Assassinated)"/ { s = $0; sub(/^engine: /, "", s); say("ROUND", s); next }
/joined team|disconnected|entered the game| dropped: / { s = $0; sub(/^engine: /, "", s); gsub(/<[0-9]+><[^>]*>/, "", s); gsub(/<>/, "", s); say("TEAM", s); next }
/^duel |^nudge / { say("DIAG", $0); next }
'
echo "$(date +%H:%M:%S) log ended: $(docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' "$C" 2>/dev/null || echo 'container gone')"
docker logs --tail 15 "$C" 2>&1 | grep -v '^t [0-9.]* sv\.time' | tail -8
