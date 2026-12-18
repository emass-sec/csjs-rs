#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 M3 (task 6d): weapon prediction's input, compared between two runs of e2e/s4/combat.sh (the Rust server and
the C server, same scenario). A client with cl_lw 1 predicts its own shots from the weapon_data deltas in
svc_clientdata (one per weapon: id, clip, next attack times, reload state ...). This reads each probe's ClientData
records and reduces them, per weapon and field, to the sequence of distinct raw values sent, with the probe time of
each change. The discrete fields (cstrike/delta.lst weapon_data: m_iClip, m_fInSpecialReload, m_fInReload,
m_fInZoom, m_iWeaponState, m_iId, iuser1) must send the same sequences, their times within TOLERANCE seconds. The
timer fields (m_flTimeWeaponIdle, m_flNextPrimaryAttack ...: seconds left, in milliseconds) count down by the frame
interval, so the values a client sees depend on where the frames fall, which two servers do not share: they are
counted, not compared. A difference in when a player joined changes what the game gives it (the first terrorist
alone on the server spawns with the bomb), so compare runs whose probes joined in the same order. The shots
themselves follow the client's commands (each command's msec decays the next-shot timer), which vary between runs;
e2e/s4/shots-check.py tells such a difference from the server's.

Usage: weapons-compare.py <run dir A> <run dir B> [probe ...]     (probes default: shooter victim t)
"""
import json
import re
import sys

TOLERANCE = 1.0
DISCRETE = {5, 7, 9, 11, 12, 13, 17}
WEAPON = re.compile(r"\((\d+), \[(.*?)\]\)")
FIELD = re.compile(r"Sent \{ index: (\d+), raw: [SU]\((-?\d+)\) \}")


def changes(path):
    """{(weapon, field): [(t, raw), ...]}: each value as first sent, and each change."""
    out = {}
    for line in open(path):
        if '"name":"ClientData"' not in line or "weapons: []" in line:
            continue
        j = json.loads(line)
        t = j.get("t")
        if t is None:
            continue
        body = j["debug"].split("weapons: ", 1)[1]
        for w, fields in WEAPON.findall(body):
            for f, raw in FIELD.findall(fields):
                seq = out.setdefault((int(w), int(f)), [])
                if not seq or seq[-1][1] != int(raw):
                    seq.append((t, int(raw)))
    return out


def main(a, b, probes):
    ok = True
    for p in probes:
        ca, cb = changes(f"{a}/probe-{p}.jsonl"), changes(f"{b}/probe-{p}.jsonl")
        keys = sorted(set(ca) | set(cb))
        bad = []
        timers = sum(1 for k in keys if k[1] not in DISCRETE)
        for k in keys:
            if k[1] not in DISCRETE:
                continue
            sa, sb = ca.get(k, []), cb.get(k, [])
            if [v for _, v in sa] != [v for _, v in sb]:
                bad.append((k, "values", [v for _, v in sa][:12], [v for _, v in sb][:12]))
            elif any(abs(x[0] - y[0]) > TOLERANCE for x, y in zip(sa, sb)):
                worst = max(abs(x[0] - y[0]) for x, y in zip(sa, sb))
                bad.append((k, f"times (worst {worst:.3f} s)", None, None))
        n = sum(len(v) for k, v in ca.items() if k[1] in DISCRETE)
        print(f"probe {p}: {len(keys) - timers} discrete weapon fields, {n} changes in A: {'same' if not bad else f'{len(bad)} differ'}"
              f"; {timers} timer fields (not compared)")
        for k, what, va, vb in bad[:10]:
            print(f"  weapon {k[0]} field {k[1]}: {what}" + (f"\n    A {va}\n    B {vb}" if va is not None else ""))
        ok = ok and not bad
    print("weapon data: same" if ok else "weapon data: differs")
    return 0 if ok else 1


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2], sys.argv[3:] or ["shooter", "victim", "t"]))
