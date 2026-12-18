# SPDX-License-Identifier: GPL-3.0-or-later
# Memory guards and cleanup shared by the browser and probe harnesses (S4 6c part 5; docs/headless-browser-memory.md).
# Sourced by POSIX sh scripts that set OUT. What it fixes, from run s6c-p5-rust1:
# - The Windows host sampler ran a fixed number of one-second samples (900 here), so after 15 minutes hostmem.log
#   stopped and the watchdog kept reading its last line: the host floor was checked against a stale value. Now the
#   sampler runs for as long as the caller asks, and the watchdog fails closed: a sample older than HOST_STALE_S
#   stops the guarded containers, because the host safeguard can no longer be checked.
# - The cleanup ran under `set -e`, and a `kill` of a sampler that had already exited, as the last command of an
#   `&&` list, aborted it before `docker stop`: the server, proxy and asset containers were left running. Now
#   cleanup runs with `set +e`, and each stop is bounded by `timeout` and escalates to `docker kill`.
#
# Settings: WATCH_FLOOR_MB (VM MemAvailable floor, 2000), HOST_FLOOR_MB (host free commit floor, 3000), HOST_START_MB
# (refuse to start below, 8000), HOST_STALE_S (15), HOST_WATCH (0 turns the host sampler off).

WATCH_FLOOR_MB="${WATCH_FLOOR_MB:-2000}"; HOST_FLOOR_MB="${HOST_FLOOR_MB:-3000}"; HOST_START_MB="${HOST_START_MB:-8000}"
HOST_STALE_S="${HOST_STALE_S:-15}"; HOST_WATCH="${HOST_WATCH:-1}"

guard_log() { echo "$(date +%s) $*" | tee -a "$OUT/watchdog.log" >&2; }

# The newest host sample: free commit (MB), and its age in seconds (empty when there is none).
host_free() { tail -n 1 "$OUT/hostmem.log" 2>/dev/null | tr -d '\r' | awk 'NF == 3 {print $2}'; }
host_age() { tail -n 1 "$OUT/hostmem.log" 2>/dev/null | tr -d '\r' | awk -v now="$(date +%s)" 'NF == 3 {print now - $1}'; }

# guard_host_start <seconds>: sample the Windows host's free commit each second for that long (one long-lived
# powershell.exe, which ends by itself so that none is left behind on the Windows side), and refuse to start below
# HOST_START_MB. Sets HOSTPS and h (the free commit at start).
guard_host_start() {
  if [ "$HOST_WATCH" = 0 ]; then
    echo "HOST_WATCH=0: host commit watchdog off" >&2; return 0
  fi
  command -v powershell.exe >/dev/null 2>&1 || { echo "no powershell.exe: host commit watchdog off (not WSL?)" >&2; return 0; }
  _cmd='$ErrorActionPreference="Stop"; $end=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()+'"$1"'; while([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() -lt $end){ $o=Get-CimInstance Win32_OperatingSystem; "{0} {1} {2}" -f [DateTimeOffset]::UtcNow.ToUnixTimeSeconds(),[int]($o.FreeVirtualMemory/1024),[int]($o.FreePhysicalMemory/1024); Start-Sleep -Milliseconds 1000 }'
  powershell.exe -NoProfile -Command "$_cmd" > "$OUT/hostmem.log" 2>/dev/null & HOSTPS=$!
  sleep 3; h=$(host_free)
  [ -n "$h" ] || { echo "host memory sampler gave no value" >&2; kill "$HOSTPS" 2>/dev/null; exit 1; }
  if [ "$h" -lt "$HOST_START_MB" ]; then
    echo "host free commit $h MB is below HOST_START_MB=$HOST_START_MB: close memory-heavy Windows programs first" >&2
    kill "$HOSTPS" 2>/dev/null; exit 1
  fi
}

# stop_containers <name>...: stop the running ones (SIGTERM, SIGKILL after 5 s), escalating to `docker kill` when
# `docker stop` fails or hangs; every docker call is bounded, so an unresponsive container cannot hang the caller.
stop_containers() {
  for _c in "$@"; do
    [ "$(timeout 10 docker inspect -f '{{.State.Running}}' "$_c" 2>/dev/null)" = true ] || continue
    timeout 20 docker stop -t 5 "$_c" >/dev/null 2>&1 && continue
    guard_log "stop: docker stop of $_c failed or timed out: docker kill"
    timeout 20 docker kill "$_c" >/dev/null 2>&1 || guard_log "stop: docker kill of $_c failed"
  done
}

# guard_watch_start <container>...: each second, log VM and host memory to mem.log and stop the named containers
# when the VM or the host runs low, or when the host sampler has gone stale while one of them runs. Sets WATCH.
guard_watch_start() {
  ( set +e
    while :; do
      a=$(awk '/^MemAvailable/ {print int($2 / 1024)}' /proc/meminfo); hf=$(host_free); age=$(host_age)
      echo "$(date +%s) $a ${hf:--}" >> "$OUT/mem.log"
      reason=""
      [ "$a" -lt "$WATCH_FLOOR_MB" ] && reason="VM MemAvailable $a MB is below $WATCH_FLOOR_MB"
      [ -n "$hf" ] && [ "$hf" -lt "$HOST_FLOOR_MB" ] && reason="host free commit $hf MB is below $HOST_FLOOR_MB"
      if [ -n "${HOSTPS:-}" ] && { [ -z "$age" ] || [ "$age" -gt "$HOST_STALE_S" ]; }; then
        reason="host memory sampler stale (newest sample ${age:-missing} s old): the host safeguard cannot be checked"
      fi
      if [ -n "$reason" ]; then
        for c in "$@"; do
          if [ "$(timeout 10 docker inspect -f '{{.State.Running}}' "$c" 2>/dev/null)" = true ]; then
            guard_log "watchdog: $reason: stopping $*"; stop_containers "$@"; break
          fi
        done
      fi
      sync
      sleep 1
    done ) & WATCH=$!
}

# guard_stop_samplers: end the watchdog and the host sampler (either may have exited already).
guard_stop_samplers() {
  for _p in ${WATCH:-} ${HOSTPS:-}; do kill "$_p" 2>/dev/null || true; done
  WATCH=""; HOSTPS=""
}
