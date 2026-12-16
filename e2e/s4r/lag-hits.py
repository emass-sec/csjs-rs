#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R3: hit registration against a moving target with simulated latency, per case (server, round trip, sv_unlag),
# from runs of e2e/s4r/lag-combat.sh.
# Per run: the shooter's shots while the victim was alive (m4a1 clip decrements inside the fire windows, before the
# victim's m4a1 death in that window, both in the shooter's clock), the victim's hits (Damage with health taken, its
# own clock), hits while it was strafing (by its schedule, not its measured speed), the hitgroups inferred from health taken, the health taken, and for Rust the
# move log's rewind counters (moved, put back, left where the game put them, put back but not bit-exact).
# Hitgroups are inferred, not read: the victim has no armour and takes teammate damage (x0.35, player.cpp:1181), so an
# M4A1 hit (32, x0.97 per 500 units) takes about 8 on a leg (x0.75), 10-11 on the chest or an arm (x1, not told
# apart), 13-14 on the stomach (x1.25) and 43-45 on the head (x4) at these ranges.
# Usage: e2e/s4r/lag-hits.py <run dir>...   (runs with the same server, rtt_ms and sv_unlag are pooled into one case)
import importlib.util
import json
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


def hitgroup(taken):
    if taken >= 30:
        return 'head'
    if taken >= 13:
        return 'stomach'
    if taken >= 10:
        return 'chest/arm'
    return 'leg'


def settings(run):
    kv = dict(line.strip().split('=', 1) for f in ('lag.txt', 'reference.txt') for line in open(f'{run}/{f}') if '=' in line)
    return kv


def run_stats(run):
    kv = settings(run)
    rounds, taps, period = int(kv['rounds']), int(kv['taps']), float(kv['period_s'])
    clip = w.changes(f'{run}/probe-shooter.jsonl').get((22, 5), [])  # the m4a1 (id 22) clip
    shots = [t for (t, v), (_, v0) in zip(clip[1:], clip) if v < v0 for _ in range(v0 - v)]
    s = cs.summary(run)
    kills = [t for t, d in s['deaths'] if d['weapon'] == 'm4a1']
    live = 0
    for r in range(rounds):
        lo = 12 + r * period
        hi = lo + taps * 0.5
        hi = min([hi] + [t for t in kills if lo <= t < hi])
        live += sum(1 for t in shots if lo <= t <= hi)
    hits = [(t, taken) for t, taken, _ in s['hits']]
    moving = sum(1 for t, _ in hits if int(t) % 3 != 2)  # csrs-probe --strafe: right, left, then stands (victim's clock)
    groups = {}
    for _, taken in hits:
        groups[hitgroup(taken)] = groups.get(hitgroup(taken), 0) + 1
    lc, lat = None, None
    if os.path.exists(f'{run}/movelog.jsonl'):
        lc, lats = [0, 0, 0, 0], {}
        for line in open(f'{run}/movelog.jsonl'):
            r = json.loads(line)
            for k, v in enumerate(r['lc']):
                lc[k] += v
            lats.setdefault(r['c'], []).append(r.get('lat', 0.0))
        # The server's measure of each client's round trip (cl->latency), median per client, in ms.
        lat = {c: round(1000 * sorted(v)[len(v) // 2]) for c, v in sorted(lats.items())}
    server = 'C' if kv['server'].startswith('C') else 'Rust'
    return (server, int(kv['rtt_ms']), int(kv['sv_unlag'])), dict(shots=len(shots), live=live, hits=len(hits), moving=moving, groups=groups,
                                                                  taken=sorted(x for _, x in hits), kills=len(kills), lc=lc, lat=lat)


def main(runs):
    cases = {}
    for run in runs:
        key, st = run_stats(run)
        cases.setdefault(key, []).append((os.path.basename(run.rstrip('/')), st))
    for (server, rtt, unlag), rs in sorted(cases.items(), key=lambda kv: (kv[0][1], -kv[0][2], kv[0][0])):
        live = sum(st['live'] for _, st in rs)
        hits = sum(st['hits'] for _, st in rs)
        groups = {}
        for _, st in rs:
            for g, n in st['groups'].items():
                groups[g] = groups.get(g, 0) + n
        rate = f'{hits / live:.2f}' if live else '-'
        print(f'== {server:4} rtt {rtt:3} ms sv_unlag {unlag}: runs {len(rs)}, shots at the live victim {live}, hits {hits} (rate {rate}), '
              f'while moving {sum(st["moving"] for _, st in rs)}, kills {sum(st["kills"] for _, st in rs)}, hitgroups {dict(sorted(groups.items()))}')
        for name, st in rs:
            lc = f', rewind moved/back/left/inexact {st["lc"]}, server-measured latency ms per client {st["lat"]}' if st['lc'] else ''
            print(f'   {name}: shots {st["shots"]} (live {st["live"]}), hits {st["hits"]}, health taken {st["taken"]}{lc}')


if __name__ == '__main__':
    assert [hitgroup(x) for x in (8, 10, 11, 13, 14, 43)] == ['leg', 'chest/arm', 'chest/arm', 'stomach', 'stomach', 'head']
    main(sys.argv[1:])
