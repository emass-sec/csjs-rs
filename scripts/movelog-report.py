#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""PT phase 2 movement anomaly: a report on a move log (`csrs-server --movelog`, or `MOVELOG=1 scripts/play-replay.sh`).

Usage: scripts/movelog-report.py <movelog.jsonl> [client index ...] [--browser <browser log> ...]

Each line is one client move packet as the server ran it. The report covers, per client (network clients only; bots
send no packets):
- the client's frame time: each new command's `msec` is one client frame, so a browser stall shows as a long command;
- the client's clock against the server's: the commands' total time against host time;
- packet arrival: gaps between a client's packets, and packets that arrived in the same server frame (bursts);
- the netchan: sequence steps other than the packet's command count (lost or choked commands), backups the server ran
  again (`runs` above the new commands), commands the clock gate refused;
- movement: horizontal speed over the packet's commands above what a player can reach, and the origin at the start
  of a packet differing from where the previous packet left it (something moved the player between its own moves:
  a respawn, the game, or a rewind not put back);
- turning: yaw change per command against its neighbours;
- the lag-compensation rewind: players moved, put back, and left where the game put them.
Times are the server's host time in seconds (`t`).

`--browser <log>` (a console log kept by scripts/play-browser.sh, with e2e/s4r/browser-diag.js pasted in): its
[diag] lines placed on the server's clock (the server's start from exit.txt beside the move log; the browser's log
times are local), each pointer-lock movement spike with the nearest single-command yaw jump of 45 degrees or more
within a second, and each long frame with the nearest long command (33 ms or more).

A log made from a capture (`verify_capture --movelog`, either server) has the client's fields only: the movement,
backup and rewind parts are skipped, and its `s2c` lines (each server datagram's time) add the server-to-client
delivery timing.
"""
import datetime
import json
import math
import os
import re
import sys
from collections import Counter, defaultdict

SPEED = 320.0  # units/s: above sv_maxspeed 250 with room for air strafing and slopes; a gross check only
JUMP = 8.0  # units: a start-of-packet jump worth listing


def yaw_delta(a, b):
    return (b - a + 180.0) % 360.0 - 180.0


def main():
    args = sys.argv[1:]
    browsers = [args[i + 1] for i, a in enumerate(args) if a == "--browser"]
    rest = [a for i, a in enumerate(args) if a != "--browser" and (i == 0 or args[i - 1] != "--browser")]
    path = rest[0]
    only = {int(x) for x in rest[1:]}
    by = defaultdict(list)
    s2c = defaultdict(list)
    for line in open(path):
        j = json.loads(line)
        if only and j["c"] not in only:
            continue
        if "s2c" in j:
            s2c[j["c"]].append((j["s2c"], j["len"]))
        else:
            by[j["c"]].append(j)
    # Movement and turning are judged only while the player is alive and not observing (a dead player's camera
    # follows others: its origin and angles jump with the target); `dead`/`obs` are absent in older logs.
    alive = lambda r: r.get("dead", 0) == 0 and r.get("obs", 0) == 0
    print(f"# Move log report: {path}")
    for c, rows in sorted(by.items()):
        ms = [m for r in rows for m in r["ms"]]
        t0, t1 = rows[0]["t"], rows[-1]["t"]
        print(f"\n## Client slot {c}: {len(rows)} packets, {len(ms)} new commands, t {t0:.1f} to {t1:.1f} s")
        if not ms:
            continue
        hist = Counter(ms)
        common = ", ".join(f"{k} ms x{v}" for k, v in hist.most_common(6))
        print(f"- command msec: most common {common}; median {sorted(ms)[len(ms) // 2]}; max {max(ms)}")
        for lim in (20, 33, 50, 100):
            print(f"  - commands of {lim} ms or more: {sum(1 for m in ms if m >= lim)}")
        long = [(r["t"], m) for r in rows for m in r["ms"] if m >= 33]
        if long:
            print("  - the long ones (t, msec): " + ", ".join(f"{t:.1f} {m}" for t, m in long[:40]) + (" ..." if len(long) > 40 else ""))
        # The client's clock: command time against host time, over the whole session and per 10 s window.
        dur = t1 - t0
        print(f"- client time {sum(ms) / 1000:.2f} s over host time {dur:.2f} s (ratio {sum(ms) / 1000 / max(dur, 1e-9):.4f})")
        # Arrival: gaps and bursts.
        gaps = [(b["t"] - a["t"], b["t"]) for a, b in zip(rows, rows[1:])]
        # A server log's `t` is the frame's host time (equal: the same frame); a capture's is the read time.
        same_frame = sum(1 for g, _ in gaps if g < (1e-6 if "o0" in rows[0] else 1e-3))
        gs = sorted(g for g, _ in gaps)
        print(f"- packet gaps: median {gs[len(gs) // 2] * 1000:.1f} ms, 99th percentile {gs[int(len(gs) * 0.99)] * 1000:.1f} ms, max {gs[-1] * 1000:.1f} ms; "
              + ("packets in the same server frame as the previous one: " if "o0" in rows[0] else "packets under 1 ms after the previous one: ") + f"{same_frame}")
        big = [(t, g) for g, t in gaps if g >= 0.1]
        if big:
            print(f"  - gaps of 100 ms or more: {len(big)}: " + ", ".join(f"{t:.1f} ({g * 1000:.0f} ms)" for t, g in big[:30]))
        # The netchan.
        steps = Counter()
        odd = []
        for a, b in zip(rows, rows[1:]):
            d = b["seq"] - a["seq"]
            if d != b["nc"]:
                steps[(d, b["nc"])] += 1
                odd.append((b["t"], d, b["nc"], b["drop"], b["runs"]))
        server = "o0" in rows[0]  # a server log; a capture log has the client's fields only
        reruns = [(r["t"], r["runs"] - r["nc"]) for r in rows if server and r["runs"] > r["nc"]]
        refused = [(r["t"], r["refused"]) for r in rows if server and r["refused"]]
        print(f"- sequence steps not equal to the packet's new commands: {sum(steps.values())}" + (f" {dict(steps.most_common(5))} (step, commands)" if steps else ""))
        if odd:
            print("  - first ones (t, step, commands, netchan drop, runs): " + ", ".join(f"{t:.1f} {d} {n} {dr} {ru}" for t, d, n, dr, ru in odd[:15]))
        if not server:
            effective = [(r["t"], r["drop"] - (r["nc"] - 1)) for r in rows if r["drop"] - (r["nc"] - 1) > 0]
            print(f"- packets after a loss (netchan drop above the commands, so the server runs backups): {len(effective)}"
                  + ("; at " + ", ".join(f"{t:.1f} (+{n})" for t, n in effective[:20]) if effective else ""))
        print(f"- backups run again: {len(reruns)} packets, {sum(n for _, n in reruns)} commands" + ("; at " + ", ".join(f"{t:.1f} (+{n})" for t, n in reruns[:20]) if reruns else ""))
        print(f"- commands refused by the clock gate: {sum(n for _, n in refused)}")
        # Movement.
        fast, jumps = [], []
        for a, b in zip(rows, rows[1:]) if server else []:
            if not (alive(a) and alive(b)):
                continue
            dt = sum(b["ms"]) / 1000.0
            dx, dy = b["o1"][0] - b["o0"][0], b["o1"][1] - b["o0"][1]
            if dt > 0 and math.hypot(dx, dy) / dt > SPEED and math.hypot(dx, dy) > 2.0:
                fast.append((b["t"], math.hypot(dx, dy), dt * 1000, math.hypot(*b["v1"][:2])))
            j = math.dist(a["o1"], b["o0"])
            if j > JUMP:
                jumps.append((b["t"], j, a["o1"], b["o0"]))
        if not server:
            fast = jumps = None
        if server:
          print(f"- packets moving faster than {SPEED:.0f} u/s horizontally: {len(fast)}" + (
            "; first (t, distance, msec, speed after): " + ", ".join(f"{t:.1f} {d:.1f} {m:.0f} {v:.0f}" for t, d, m, v in fast[:15]) if fast else ""))
          print(f"- start-of-packet jumps over {JUMP:.0f} units (the player moved between its own packets): {len(jumps)}")
          for t, j, a, b in jumps[:25]:
              print(f"  - {t:.1f}: {j:.1f} units, {[round(x) for x in a]} -> {[round(x) for x in b]}")
        # Turning: yaw change per command, against the median of the session.
        yaws = [(r["t"], a[1], m, alive(r)) for r in rows for a, m in zip(r["ang"], r["ms"])]
        dys = [(t, abs(yaw_delta(y0, y1)), m) for (_, y0, _, l0), (t, y1, m, l1) in zip(yaws, yaws[1:]) if l0 and l1]
        moving = sorted(d for _, d, _ in dys if d > 0.01)
        if moving:
            med = moving[len(moving) // 2]
            spikes = [(t, d, m) for t, d, m in dys if d > max(20 * med, 5.0)]
            print(f"- yaw change per command while turning: median {med:.3f} deg; changes over 20 x that and 5 deg: {len(spikes)}" + (
                "; (t, deg, msec): " + ", ".join(f"{t:.1f} {d:.1f} {m}" for t, d, m in spikes[:20]) if spikes else ""))
        # The rewind.
        if not server:
            continue
        lc = [r["lc"] for r in rows]
        left = [(r["t"], r["lc"][2]) for r in rows if r["lc"][2]]
        print(f"- rewind: players moved {sum(x[0] for x in lc)}, put back {sum(x[1] for x in lc)}, left where the game put them {sum(x[2] for x in lc)}, put back not bit-exact {sum(x[3] for x in lc if len(x) > 3)}"
              + ("; at " + ", ".join(f"{t:.1f}" for t, _ in left[:20]) if left else ""))
    report_s2c(s2c)
    if browsers:
        report_browser(path, browsers, by)


def report_s2c(s2c):
    for c, xs in sorted(s2c.items()):
        gaps = sorted(b[0] - a[0] for a, b in zip(xs, xs[1:]))
        if not gaps:
            continue
        big = [(b[0], b[0] - a[0]) for a, b in zip(xs, xs[1:]) if b[0] - a[0] >= 0.1]
        burst = sum(1 for g in gaps if g < 0.001)
        print(f"\n## Server to client, connection {c}: {len(xs)} datagrams, {sum(n for _, n in xs) / 1024:.0f} KiB")
        print(f"- gaps: median {gaps[len(gaps) // 2] * 1000:.1f} ms, 99th percentile {gaps[int(len(gaps) * 0.99)] * 1000:.1f} ms, max {gaps[-1] * 1000:.1f} ms; "
              f"datagrams under 1 ms after the previous one: {burst}")
        if big:
            print(f"- gaps of 100 ms or more: {len(big)}: " + ", ".join(f"{t:.1f} ({g * 1000:.0f} ms)" for t, g in big[:20]))


def report_browser(path, logs, by):
    exit_txt = os.path.join(os.path.dirname(path), "exit.txt")
    m = re.search(r"started (\S+)", open(exit_txt).read()) if os.path.exists(exit_txt) else None
    if not m:
        print("\n## Browser: no exit.txt with the server's start beside the move log; not placed")
        return
    started = datetime.datetime.fromisoformat(m.group(1)[:26].rstrip("Z") + "+00:00").timestamp()
    year = datetime.datetime.fromtimestamp(started).year
    jumps, longs = [], []
    for c, rows in by.items():
        seq = [(r["t"], a[1], m_) for r in rows if r.get("dead", 0) == 0 and r.get("obs", 0) == 0 for a, m_ in zip(r["ang"], r["ms"])]
        jumps += [(t, c, abs(yaw_delta(y0, y1))) for (_, y0, _), (t, y1, _) in zip(seq, seq[1:]) if abs(yaw_delta(y0, y1)) >= 45]
        longs += [(r["t"], c, m_) for r in rows for m_ in r["ms"] if m_ >= 33]
    for log in logs:
        ev = []
        for line in open(log, errors="replace"):
            x = re.match(r"\[\d+:\d+:(\d{2})(\d{2})/(\d{2})(\d{2})(\d{2})\.(\d{3}):INFO:CONSOLE:\d+\] \"\[diag\] (movement spike|long frame|long task|mark forward|mark turn|on)([^\"]*)", line)
            if x:
                mo, d, hh, mi, ss, ms_ = map(int, x.groups()[:6])
                wall = datetime.datetime(year, mo, d, hh, mi, ss, ms_ * 1000).timestamp()  # the browser's local time
                ev.append((wall - started, x.group(7), x.group(8).strip()))
        print(f"\n## Browser log {log}: {len(ev)} [diag] lines")
        for kind in ("movement spike", "long frame", "long task", "mark forward", "mark turn"):
            print(f"- {kind}: {sum(1 for _, k, _ in ev if k == kind)}")
        for t, k, text in ev:
            if k == "movement spike":
                near = min(jumps, key=lambda j: abs(j[0] - t), default=None)
                hit = f"yaw jump {near[2]:.1f} deg, client {near[1]}, at {near[0]:.1f} ({near[0] - t:+.2f} s)" if near and abs(near[0] - t) <= 1.0 else "no yaw jump within 1 s"
                print(f"  - {t:.1f} s: spike {text}: {hit}")
            elif k == "long frame":
                near = min(longs, key=lambda j: abs(j[0] - t), default=None)
                hit = f"command of {near[2]} ms, client {near[1]}, at {near[0]:.1f}" if near and abs(near[0] - t) <= 1.0 else "no long command within 1 s"
                print(f"  - {t:.1f} s: frame {text}: {hit}")
            elif k.startswith("mark"):
                # A person's mark comes after what they saw: look 3 s back and 0.5 s on, each kind of evidence apart.
                def seen(xs):
                    return [x for x in xs if -3.0 <= x[0] - t <= 0.5]
                br = [(bt, bk) for bt, bk, _ in ev if bk in ("movement spike", "long frame", "long task") and -3.0 <= bt - t <= 0.5]
                print(f"  - {t:.1f} s: {k}: yaw jumps {[(round(j[0] - t, 2), round(j[2])) for j in seen(jumps)]}, "
                      f"long commands {[(round(j[0] - t, 2), j[2]) for j in seen(longs)]}, browser {[(round(bt - t, 2), bk) for bt, bk in br]}")
        matched = sum(1 for t, k, _ in ev if k == "movement spike" and any(abs(j[0] - t) <= 1.0 for j in jumps))
        spikes = sum(1 for _, k, _ in ev if k == "movement spike")
        print(f"- spikes matched to a yaw jump within 1 s: {matched} of {spikes}; yaw jumps of 45 deg or more in the move log: {len(jumps)}")


if __name__ == "__main__":
    main()
