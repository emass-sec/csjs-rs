#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# An independent watchdog for one browser session (S4 6c part 5). In run s6c-p5-rust1 the browser container filled its
# memory limit and stalled: the driver's own deadline (a timer inside the container) never fired, the metrics sampler
# hung in `docker exec`, and the harness waited for almost two hours. This runs outside the container as a separate
# process and reads the container's cgroup and processes from the host (no `docker exec`), so it keeps working when
# the container does not respond. Every INTERVAL seconds it appends a line to metrics.log, and it stops the container
# when one of these holds, after writing what it saw to watchdog-evidence.txt:
#   - deadline: <deadline> seconds since the container started;
#   - memory stall: for STALL_SAMPLES samples in a row, anonymous memory at STALL_ANON_PCT % of the limit or more, or
#     the cgroup's "full" memory pressure (PSI avg10, the share of time every task waited for memory) at STALL_PSI_FULL
#     or more;
#   - no progress: PROGRESS_FILE unchanged for PROGRESS_S seconds (0 turns this off).
# The stop is `docker stop -t 5` (SIGTERM, then SIGKILL), escalating to `docker kill`; if the client's docker CLI
# (client-pid) is still running 15 s later, it is killed too.
#
# Usage: session-watch.sh <container> <out-dir> <deadline-seconds> [<client-pid>] [<server-container>]
# metrics.log line: epoch, "cg" memory.current memory.max, memory.events, anon/file/shmem from memory.stat, PSI
# (psi_some, psi_full: avg10), "|" resident MB/count per kind of process (browser, renderer, gpu, utility, zygote, node,
# other) and browser_anon (RssAnon of the browser main process), "|" the server container's CPU and memory, "|" "cpu"
# and the cumulative CPU time (utime + stime, clock ticks) per kind of process. threads.log: each sample, the browser main
# process's threads (name and cumulative ticks), for which of its threads is busy.
set -u
C="$1"; OUT="$2"; DEADLINE="$3"; CPID="${4:-}"; SERVER="${5:-}"
INTERVAL="${INTERVAL:-5}"; STALL_SAMPLES="${STALL_SAMPLES:-4}"; STALL_ANON_PCT="${STALL_ANON_PCT:-90}"
STALL_PSI_FULL="${STALL_PSI_FULL:-40}"; PROGRESS_S="${PROGRESS_S:-0}"; PROGRESS_FILE="${PROGRESS_FILE:-}"
log() { echo "$(date +%s) session-watch: $*" | tee -a "$OUT/watchdog.log" >&2; }
alive() { [ -z "$CPID" ] || kill -0 "$CPID" 2>/dev/null; }

i=0
until id=$(timeout 10 docker inspect -f '{{.Id}}' "$C" 2>/dev/null); do
  i=$((i + 1)); { [ "$i" -gt 120 ] || ! alive; } && exit 0
  sleep 1
done
CG="/sys/fs/cgroup/system.slice/docker-$id.scope"
[ -d "$CG" ] || log "no cgroup at $CG: memory checks off, deadline only"
start=$(date +%s); stall=0

kind() {
  case "$1" in *--type=renderer*) echo renderer ;; *--type=gpu-process*) echo gpu ;; *--type=utility*) echo utility ;;
    *--type=zygote*) echo zygote ;; node*) echo node ;; *chrome*) echo browser ;; *) echo other ;; esac
}
# One line per process: kind VmRSS_kB RssAnon_kB pid cpu_ticks (read on the host: the processes run as this user).
# The command name in /proc/<pid>/stat is in parentheses and may hold spaces: the fields after it are counted from ")".
ticks() { sed 's/.*) //' "$1" 2>/dev/null | awk '{print $12 + $13}'; }
procs() {
  for p in $(cat "$CG/cgroup.procs" 2>/dev/null); do
    r=$(awk '/^VmRSS/ {print $2}' "/proc/$p/status" 2>/dev/null); [ -n "$r" ] || continue
    an=$(awk '/^RssAnon/ {print $2}' "/proc/$p/status" 2>/dev/null)
    echo "$(kind "$(tr '\0' ' ' < "/proc/$p/cmdline" 2>/dev/null)") $r ${an:-0} $p $(ticks "/proc/$p/stat")"
  done
}
stat_of() { awk -v k="$1" '$1 == k {print $2}' "$CG/memory.stat" 2>/dev/null; }
evidence() {
  { echo "== $(date +%s) $1 ($(( $(date +%s) - start )) s after the container started)"
    for x in memory.current memory.max memory.peak memory.events memory.pressure cpu.pressure memory.stat; do
      echo "-- $x"; cat "$CG/$x" 2>/dev/null
    done
    echo "-- processes: kind VmRSS_kB RssAnon_kB pid cpu_ticks command"
    procs | while read -r k r an p tk; do echo "$k $r $an $p $tk $(tr '\0' ' ' < "/proc/$p/cmdline" 2>/dev/null | cut -c1-200)"; done
    for p in $(procs | awk '$1 == "browser" {print $4}'); do echo "-- smaps_rollup of browser main process $p"; cat "/proc/$p/smaps_rollup" 2>/dev/null; done
    echo "-- client.jsonl (last 5 lines)"; tail -n 5 "$OUT/client.jsonl" 2>/dev/null | cut -c1-400
    echo "-- kernel OOM lines"; timeout 5 dmesg 2>/dev/null | grep -iE "oom|killed process" | tail -n 20
  } >> "$OUT/watchdog-evidence.txt" 2>&1
}
stop() {
  log "$1: evidence in watchdog-evidence.txt; stopping $C"
  evidence "$1"
  if ! timeout 20 docker stop -t 5 "$C" >/dev/null 2>&1; then
    log "docker stop of $C failed or timed out: docker kill"
    timeout 20 docker kill "$C" >/dev/null 2>&1 || log "docker kill of $C failed"
  fi
  if [ -n "$CPID" ]; then
    i=0; while alive && [ "$i" -lt 15 ]; do sleep 1; i=$((i + 1)); done
    if alive; then log "the client's docker CLI is still running: killing it"; kill "$CPID" 2>/dev/null; sleep 2; kill -9 "$CPID" 2>/dev/null; fi
  fi
  exit 0
}

while :; do
  [ "$(timeout 10 docker inspect -f '{{.State.Running}}' "$C" 2>/dev/null)" = true ] || exit 0
  alive || exit 0
  now=$(date +%s)
  cur=$(cat "$CG/memory.current" 2>/dev/null); max=$(cat "$CG/memory.max" 2>/dev/null)
  ev=$(awk '{printf "%s %s ", $1, $2}' "$CG/memory.events" 2>/dev/null)
  anon=$(stat_of anon); file=$(stat_of file); shmem=$(stat_of shmem)
  psis=$(awk '$1 == "some" {split($2, a, "="); print a[2]}' "$CG/memory.pressure" 2>/dev/null)
  psif=$(awk '$1 == "full" {split($2, a, "="); print a[2]}' "$CG/memory.pressure" 2>/dev/null)
  pr=$(procs)
  pl=$(echo "$pr" | awk 'NF {s[$1] += $2; n[$1]++; if ($1 == "browser") ba += $3} END {printf "| "; for (k in s) printf "%s %d/%d ", k, s[k] / 1024, n[k]; printf "browser_anon %d ", ba / 1024}')
  cpu=$(echo "$pr" | awk 'NF {c[$1] += $5} END {printf "| cpu "; for (k in c) printf "%s %d ", k, c[k]}')
  bp=$(echo "$pr" | awk '$1 == "browser" {print $4; exit}')
  if [ -n "$bp" ]; then
    { printf '%s' "$now"; for t in /proc/"$bp"/task/*; do printf ' %s=%s' "$(tr ' ' '_' < "$t/comm" 2>/dev/null)" "$(ticks "$t/stat")"; done; echo; } >> "$OUT/threads.log" 2>/dev/null
  fi
  sv=""; [ -n "$SERVER" ] && sv=$(timeout 8 docker stats --no-stream --format '{{.CPUPerc}} {{.MemUsage}}' "$SERVER" 2>/dev/null)
  echo "$now cg ${cur:-?} ${max:-?} ${ev}anon ${anon:-?} file ${file:-?} shmem ${shmem:-?} psi_some ${psis:-?} psi_full ${psif:-?} $pl| server $sv $cpu" >> "$OUT/metrics.log"
  [ $((now - start)) -ge "$DEADLINE" ] && stop "deadline: $DEADLINE s since the container started"
  if [ -n "${anon:-}" ] && [ -n "${max:-}" ] && [ "$max" != max ]; then
    if [ $((anon * 100)) -ge $((max * STALL_ANON_PCT)) ] || awk -v p="${psif:-0}" -v t="$STALL_PSI_FULL" 'BEGIN {exit !(p >= t)}'; then
      stall=$((stall + 1))
    else
      stall=0
    fi
    [ "$stall" -ge "$STALL_SAMPLES" ] && stop "memory stall: anonymous memory $((anon / 1048576)) MB of $((max / 1048576)) MB, full memory pressure ${psif:-?} (avg10), $stall samples in a row"
  fi
  if [ "$PROGRESS_S" -gt 0 ] && [ -n "$PROGRESS_FILE" ] && [ -f "$PROGRESS_FILE" ]; then
    age=$((now - $(stat -c %Y "$PROGRESS_FILE")))
    [ "$age" -ge "$PROGRESS_S" ] && stop "no progress: $(basename "$PROGRESS_FILE") unchanged for $age s"
  fi
  sleep "$INTERVAL"
done
