#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 PT phase 2: the end-of-session report of a play session on the Rust server.

Usage: scripts/play-report.py <run dir>

Reads what the session left in its folder, each part only if present:
- metrics.jsonl (`csrs-server --metrics`): frame cost and gaps, packets and bytes, entities, clients, marks;
- server.log (`csrs-server`'s output): fail-stops ("stopping"), panics, engine errors, the console's commands and marks,
  the status lines (to place a mark in the log);
- replay.json (`csrs-server --replay`): whether the recording replays to the same output;
- client-*.jsonl (e2e/a0/drive.mjs with PREDICTION=1): the browser's prediction corrections (`cl_showerror`);
- probe-*.out (csrs-probe summaries): read errors and refused commands.
Prints the bugs at the marks (each mark with the log lines around it), the anomalies, and the performance, with times
in seconds after the server started. Prediction corrections in a manual session are seen in the browser
(`developer 1; cl_showerror 1`) and noted with a mark: the server cannot see them.
"""
import glob
import json
import os
import re
import sys

SLOW_GAP_MS = 100.0
SLOW_FRAME_MS = 10.0


def load_jsonl(path):
    out = []
    for line in open(path, errors="replace"):
        line = line.strip()
        if line.startswith("{"):
            try:
                out.append(json.loads(line))
            except json.JSONDecodeError:
                pass
    return out


def main():
    run = sys.argv[1]
    print(f"# Session report: {run}")
    metrics = load_jsonl(f"{run}/metrics.jsonl") if os.path.exists(f"{run}/metrics.jsonl") else []
    log = open(f"{run}/server.log", errors="replace").read().splitlines() if os.path.exists(f"{run}/server.log") else []

    # Marks: from the metrics (with times), else from the log.
    marks = [(m["t"], m["note"]) for line in metrics for m in line.get("marks", [])]
    if not marks:
        marks = [(float(m.group(1)), m.group(2)) for m in (re.match(r"MARK t ([0-9.]+) sv\.time [0-9.]+ (.*)", l) for l in log) if m]
    status_at = [(i, float(m.group(1))) for i, m in ((i, re.match(r"t ([0-9.]+) sv\.time", l)) for i, l in enumerate(log)) if m]
    print()
    print(f"## Marks ({len(marks)})")
    for t, note in marks:
        print(f"- {t:.1f} s: {note}")
        # The log between the status lines around the mark (engine messages carry no times of their own).
        before = [i for i, st in status_at if st <= t]
        after = [i for i, st in status_at if st > t]
        lo = before[-1] if before else 0
        hi = after[0] if after else len(log)
        lines = [l for l in log[lo + 1:hi] if not l.startswith("t ") and not l.startswith("console:")]
        for l in lines[:12]:
            print(f"    {l[:200]}")
        if len(lines) > 12:
            print(f"    ... {len(lines) - 12} more lines")

    print()
    print("## Anomalies")
    stops = [l for l in log if "stopping" in l]
    panics = [l for l in log if "panicked" in l]
    # "rror" also matches the team name TERRORIST in the game's log lines (S4 task 9, a bot session's two
    # Terrorists_Win lines): an error is the word, case kept as the engine writes it ("Error", "error").
    errors = [l for l in log if l.startswith("engine:") and (re.search(r"\b[Ee]rror\b", l) or "refus" in l)]
    unknown = [l for l in log if l.startswith("console: unknown command")]
    print(f"- fail-stops: {len(stops)}" + "".join(f"\n    {l[:200]}" for l in stops[:5]))
    print(f"- panics: {len(panics)}" + "".join(f"\n    {l[:200]}" for l in panics[:5]))
    print(f"- engine errors and refusals: {len(errors)}" + "".join(f"\n    {l[:200]}" for l in errors[:8]))
    if unknown:
        print(f"- unknown console commands: {len(unknown)}")
    for path in sorted(glob.glob(f"{run}/probe-*.out")):
        for j in load_jsonl(path):
            if j.get("summary"):
                print(f"- {os.path.basename(path)}: active {j.get('active')}, read errors {j.get('read_errors')}, refused {j.get('refused')}")
    preds = []
    for path in sorted(glob.glob(f"{run}/client-*.jsonl")):
        ends = [j for j in load_jsonl(path) if j.get("kind") == "prediction" and j.get("label") == "end"]
        if ends:
            preds.append((os.path.basename(path), ends[-1]))
    if preds:
        for name, p in preds:
            tot = p.get("total", {})
            print(f"- prediction corrections, {name}: {tot.get('errors')} in {p.get('frames')} frames (over 1 unit {tot.get('over1')}, "
                  f"over 4 {tot.get('over4')}, max {tot.get('max')}), teleports {tot.get('teleports')}; recorder found its lines: {p.get('slotsFound')}")
    else:
        print("- prediction corrections: not recorded by the server (watch `cl_showerror 1` in the browser and mark them)")
    if metrics:
        slow = [(m["t"], m["max_gap_ms"], m["frame_ms"]["max"]) for m in metrics if m["max_gap_ms"] >= SLOW_GAP_MS or m["frame_ms"]["max"] >= SLOW_FRAME_MS]
        print(f"- slow seconds (a gap of {SLOW_GAP_MS:.0f} ms or more, or a frame of {SLOW_FRAME_MS:.0f} ms or more): {len(slow)}"
              + "".join(f"\n    {t:.0f} s: gap {g:.1f} ms, longest frame {f:.2f} ms" for t, g, f in slow[:10]))

    # Hit registration and rounds, from the game's own log lines (mp_logdetail 3: each hit is logged as
    # `"name<uid><authid><team>" attacked "..." with "weapon" (damage "N") ...`, player.cpp:895). A bot's authid is
    # ID_BOT (sv_client.c:804).
    who = r'"(.+?)<(\d+)><([^>]*)><([^>]*)>"'
    hits = [m for m in (re.search(who + " attacked " + who + r' with "([^"]+)" \(damage "(\d+)"\)', l) for l in log) if m]
    kills = [m for m in (re.search(who + " killed " + who + r' with "([^"]+)"', l) for l in log) if m]
    if hits or kills:
        kind = lambda auth: "bot" if auth == "ID_BOT" else "person"
        print()
        print("## Combat and rounds")
        pairs = {}
        for m in hits:
            k = (kind(m.group(3)), kind(m.group(7)))
            n, d = pairs.get(k, (0, 0))
            pairs[k] = (n + 1, d + int(m.group(10)))
        for (a, v), (n, d) in sorted(pairs.items()):
            print(f"- hits, {a} on {v}: {n}, damage {d}")
        print(f"- kills: {len(kills)}; by people {sum(1 for m in kills if kind(m.group(3)) == 'person')}, of people {sum(1 for m in kills if kind(m.group(7)) == 'person')}")
        people = sorted({m.group(1) for m in hits + kills if kind(m.group(3)) == "person"} | {m.group(5) for m in hits + kills if kind(m.group(7)) == "person"})
        for p in people:
            given = [m for m in hits if m.group(1) == p and kind(m.group(3)) == "person"]
            taken = [m for m in hits if m.group(5) == p and kind(m.group(7)) == "person"]
            weapons = {}
            for m in given:
                weapons[m.group(9)] = weapons.get(m.group(9), 0) + 1
            print(f"- {p}: {len(given)} hits given ({', '.join(f'{w} {c}' for w, c in sorted(weapons.items())) or 'none'}), {len(taken)} taken; "
                  f"{sum(1 for m in kills if m.group(1) == p)} kills, {sum(1 for m in kills if m.group(5) == p)} deaths")
    starts = sum(1 for l in log if 'World triggered "Round_Start"' in l)
    ends = sum(1 for l in log if 'World triggered "Round_End"' in l)
    wins = [m.group(1) for m in (re.search(r'Team "\w+" triggered "(\w+)"', l) for l in log) if m]
    if starts or ends:
        print(f"- rounds: {starts} started, {ends} ended" + (f"; team wins: {', '.join(f'{w} {wins.count(w)}' for w in sorted(set(wins)))}" if wins else ""))

    if os.path.exists(f"{run}/replay.json"):
        print()
        print("## Replay")
        for j in load_jsonl(f"{run}/replay.json"):
            same = j.get("differing_steps") == 0 and j.get("frames", 0) > 0
            print(f"- {j.get('frames')} frames, {j.get('datagrams_in')} datagrams in, {j.get('datagrams_out')} out, {j.get('marks')} marks; "
                  f"differing steps {j.get('differing_steps')}; same arguments {j.get('same_arguments')}; truncated {j.get('truncated')}: "
                  + ("the same server output" if same else f"DIFFERENT, first at {j.get('first_difference')}"))

    if metrics:
        print()
        print("## Performance")
        dur = metrics[-1]["t"]
        frames = sum(m["frames"] for m in metrics)
        p50s = sorted(m["frame_ms"]["p50"] for m in metrics if m["frames"])
        p99s = [m["frame_ms"]["p99"] for m in metrics if m["frames"]]
        maxes = [(m["frame_ms"]["max"], m["t"]) for m in metrics]
        gaps = [(m["max_gap_ms"], m["t"]) for m in metrics]
        bin_ = sum(m["in"]["bytes"] for m in metrics)
        bout = sum(m["out"]["bytes"] for m in metrics)
        peak_out = max((m["out"]["bytes"], m["t"]) for m in metrics)
        peak_in = max((m["in"]["bytes"], m["t"]) for m in metrics)
        ents = [m["entities"] for m in metrics]
        names = sorted({c["name"] for m in metrics for c in m["clients"]})
        print(f"- {dur:.0f} s, {frames} frames ({frames / max(dur, 1e-9):.1f} a second); clients seen: {', '.join(names) or 'none'}")
        if p50s:
            print(f"- frame cost: median of the per-second medians {p50s[len(p50s) // 2]:.3f} ms; worst per-second 99th percentile "
                  f"{max(p99s):.3f} ms; longest frame {max(maxes)[0]:.2f} ms at {max(maxes)[1]:.0f} s")
        print(f"- longest gap between frames: {max(gaps)[0]:.1f} ms at {max(gaps)[1]:.0f} s")
        print(f"- traffic: in {bin_ / 1024:.1f} KiB ({bin_ / 1024 / max(dur, 1e-9):.2f} KiB/s, peak {peak_in[0] / 1024:.2f} KiB/s at {peak_in[1]:.0f} s); "
              f"out {bout / 1024:.1f} KiB ({bout / 1024 / max(dur, 1e-9):.2f} KiB/s, peak {peak_out[0] / 1024:.2f} KiB/s at {peak_out[1]:.0f} s)")
        print(f"- entities in use: {min(ents)} to {max(ents)}")
        cpu = [(m["cpu_percent"], m["t"]) for m in metrics if m.get("cpu_percent") is not None]
        rss = [(m["rss_mb"], m["t"]) for m in metrics if m.get("rss_mb") is not None]
        if cpu:
            print(f"- server CPU (share of one core): mean {sum(c for c, _ in cpu) / len(cpu):.1f} %, peak {max(cpu)[0]:.1f} % at {max(cpu)[1]:.0f} s")
        if rss:
            print(f"- server resident memory: {rss[0][0]:.1f} MiB at the start, {rss[-1][0]:.1f} MiB at the end, peak {max(rss)[0]:.1f} MiB at {max(rss)[1]:.0f} s")
    stats = f"{run}/stats.txt"
    if os.path.exists(stats):
        rows = [l.split() for l in open(stats) if l.strip()]
        if rows:
            print(f"- server container (docker stats): last {rows[-1][1:]}")


if __name__ == "__main__":
    main()
