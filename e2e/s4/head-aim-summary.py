#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 6e: a session of e2e/s4/head-aim.sh classified window by window.

Usage: head-aim-summary.py <run dir> [<run dir>...]

For each window of the schedule (`reference.txt`: start in seconds, the victim's yaw from facing the shooter, the
shooter's taps), the `Damage` messages the victim read (`player.cpp`, `gmsgDamage`: armor, health taken, damage bits,
origin) and whether it died. A hit's health taken tells the hitgroup with the M4A1 through friendly fire (6d-5: 13
for the body, 43 for the head; the chest and stomach differ by their multipliers): 30 or more is the head. The
victim's times are its own (it joins about a second before the shooter); a window is taken from 0.5 s after its
start to 0.5 s after the next one's.
"""
import json
import re
import sys

BODY = re.compile(r"name: \[([0-9, ]*)\], size: [^,]*, body: Some\(\[([0-9, ]*)\]\)")


def user_messages(path):
    out = []
    for line in open(path):
        r = json.loads(line)
        if r.get("name") != "User":
            continue
        m = BODY.search(r["debug"])
        if not m:
            continue
        name = bytes(int(x) for x in m.group(1).split(",") if x.strip()).decode("latin1")
        body = bytes(int(x) for x in m.group(2).split(",") if x.strip())
        out.append((r["t"], name, body))
    return out


def main():
    for run in sys.argv[1:]:
        ref = dict(line.rstrip("\n").split("=", 1) for line in open(f"{run}/reference.txt") if "=" in line)
        schedule = [tuple(float(x) for x in w.split(":")) for w in ref["schedule"].split()]
        victim = user_messages(f"{run}/probe-victim.jsonl")
        damage = [(t, b[1]) for t, n, b in victim if n == "Damage" and len(b) > 1 and b[1] > 0]
        deaths = [t for t, n, b in user_messages(f"{run}/probe-shooter.jsonl") if n == "DeathMsg"]
        print(f"== {run}: {ref.get('server', '?')}, victim weapon {ref['weapon']}")
        for k, (start, yaw, taps) in enumerate(schedule):
            end = schedule[k + 1][0] if k + 1 < len(schedule) else start + 6
            got = [d for t, d in damage if start + 0.5 <= t < end + 0.5]
            kind = "none" if not got else ("head" if all(d >= 30 for d in got) else ("body" if all(d < 30 for d in got) else "mixed"))
            print(f"  window {start:>4.0f} s: victim yaw {yaw:>5.0f}, {taps:.0f} tap(s): health taken {got} -> {kind}")
        print(f"  deaths (shooter's DeathMsg times): {deaths}")


if __name__ == "__main__":
    main()
