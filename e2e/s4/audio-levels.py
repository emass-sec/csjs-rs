#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Reads the `audio` records of a drive.mjs session (page audio=1) and prints, per label, the audible stretches of
# the page's audio output: where the RMS of the rendered blocks rose above a threshold and for how long.
# Usage: e2e/s4/audio-levels.py <client.jsonl> [threshold]
import json
import sys

thr = float(sys.argv[2]) if len(sys.argv) > 2 else 0.005
for line in open(sys.argv[1]):
    try:
        j = json.loads(line)
    except ValueError:
        continue
    if j.get("kind") == "cmd":
        print(f"cmd {j.get('command')} visible {j.get('visible')}")
    if j.get("kind") != "audio":
        continue
    b = j.get("blocks") or []
    if not b:
        print(f"{j['label']}: no blocks {j.get('error', '')} (rate {j.get('rate')}, nodes {j.get('nodes')})")
        continue
    dt = (b[-1][0] - b[0][0]) / max(1, len(b) - 1)
    runs, cur = [], None
    for t, wall, rms, peak in b:
        if rms >= thr:
            if cur is None:
                cur = [t, t, rms, peak]
            cur[1] = t
            cur[2] = max(cur[2], rms)
            cur[3] = max(cur[3], peak)
        elif cur is not None:
            runs.append(cur)
            cur = None
    if cur is not None:
        runs.append(cur)
    mx = max(x[2] for x in b)
    print(f"{j['label']}: {len(b)} blocks of {dt * 1000:.1f} ms, {b[0][0]:.2f}-{b[-1][0]:.2f} s, max RMS {mx:.4f}")
    for s, e, rms, peak in runs:
        print(f"   audible {s:8.3f} .. {e + dt:8.3f}  ({e + dt - s:5.2f} s)  max RMS {rms:.4f} peak {peak:.3f}")
