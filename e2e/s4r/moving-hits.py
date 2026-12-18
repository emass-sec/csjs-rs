#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R3 (D36): combat against a moving target, C against Rust. Runs of e2e/s4/combat.sh with VICTIM_ARGS=--walk:
# the victim walks the probe's 8 s cycle (forward, forward while turning, backward, standing; csrs-probe --walk)
# while the shooter aims at it and fires (body in the first window, head in the second).
# Per run and window: the shooter's shots (its m4a1 clip falling, svc_clientdata weapon data), the victim's hits
# (Damage with health taken), the health taken per hit, and how many hits came while it was moving.
# Usage: e2e/s4r/moving-hits.py <run dir>...   (a run's windows split at SPLIT seconds, default 50)
import importlib.util
import os
import sys

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 's4')


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), os.path.join(HERE, name + '.py'))
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


w = load('weapons-compare')
cs = load('combat-summary')
SPLIT = float(os.environ.get('SPLIT', 50))


def run_stats(run):
    clip = w.changes(f'{run}/probe-shooter.jsonl').get((22, 5), [])  # the m4a1 (id 22) clip
    shots = [t for (t, v), (_, v0) in zip(clip[1:], clip) if v < v0 for _ in range(v0 - v)]
    hits = cs.summary(run)['hits']
    out = []
    for name, lo, hi in (('body', 0, SPLIT), ('head', SPLIT, 1e9)):
        s = [t for t in shots if lo <= t < hi]
        h = [(t, taken) for t, taken, _ in hits if lo <= t < hi]
        moving = sum(1 for t, _ in h if int(t / 2) % 4 != 3)  # csrs-probe --walk: phase 3 of 4 stands
        out.append((name, len(s), len(h), moving, sorted(x for _, x in h)))
    return out


if __name__ == '__main__':
    assert int(5.9 / 2) % 4 == 2 and int(7.0 / 2) % 4 == 3  # the walk's phase: 2 s steps, the fourth stands
    for run in sys.argv[1:]:
        for name, s, h, moving, taken in run_stats(run):
            rate = f'{h / s:.2f}' if s else '-'
            print(f'{os.path.basename(run.rstrip("/")):14} {name}: shots {s:3}, hits {h:3} (rate {rate}), while moving {moving:3}, health taken {taken}')
