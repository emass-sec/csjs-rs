#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4-R R8 (D39): what decides the victim's pose after the round-restart respawn, for runs of e2e/s4/head-aim.sh on
either server (C with SPY=1, Rust with ANIMTRACE=1), with `--nodelay` probes or Nagle (and, in the E20 runs, the
Rust server's former experimental `DEFER_SEND=1`, shown as `defer_send`).

Per run:
- transport, from the capture (times are the proxy's): each probe's commands against the server's packets on its
  connection. `after` is how long after the server's last packet a command reached the proxy (Nagle ties it to
  that packet, which carries the acknowledgement); `turnaround` is from a command reaching the proxy to the first
  server packet acknowledging it, that is the server's command processing plus its transmission delay.
- processing, from the server's trace: whether the victim's commands are processed in a frame that also built
  its client frame (`with update`), and frames with more than one of its commands.
- the respawn: `fixangle` at its first command after the round-restart spawn, and the first PostThink yaws and
  `blending[0]`.
- hitboxes: at each press of the shooter's attack, the victim's next bone setup (`blend.SetupBones`; ReGameDLL
  sets them up about every 0.2 s and for each shot's trace): its yaw, `blending[0]` and head hitbox centre
  (urban.mdl's group-1 box, read from GAME_DATA) in the victim's own frame (x forward, y left, z up from its origin).
- headshots: e2e/s4/head-aim-summary.py's windows.

Usage: GAME_DATA=<game-data root> e2e/s4r/r8-timing.py <run dir>...
       e2e/s4r/r8-timing.py --browser <browser run dir>...   (e2e/s4/browser.sh TRACE=1 T_PROBE=1)
"""
import importlib.util
import json
import math
import os
import statistics
import struct
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location('r8trace', os.path.join(HERE, 'r8-trace.py'))
r8 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(r8)


def capture(path):
    """(kind, dir, conn, t seconds, data) records of a csrs-capture file (crates/csrs-capture/src/format.rs)."""
    b = open(path, 'rb').read()
    assert b[:8] == b'CSRSCAP\0', path
    at, out = 12, []
    while at + 18 <= len(b):
        kind, d, conn, t, n = struct.unpack_from('<BBIQI', b, at)
        at += 18
        out.append((kind, d, conn, t / 1e6, b[at:at + n]))
        at += n
    return out


def connections(recs):
    """Probe name -> netchan datagrams (t, dir, seq, ack); the name from the connect packet's userinfo."""
    names, dgrams = {}, {}
    for kind, d, conn, t, data in recs:
        if kind != 2 or len(data) < 8:
            continue
        head = struct.unpack_from('<I', data)[0]
        if head == 0xFFFFFFFF:
            if d == 0 and b'connect' in data[:32]:
                i = data.find(b'\\name\\')
                if i >= 0:
                    names[conn] = data[i + 6:].split(b'\\')[0].split(b'"')[0].decode('latin1')
            continue
        if head == 0xFFFFFFFE:
            continue  # a split packet
        seq, ack = struct.unpack_from('<II', data)
        dgrams.setdefault(conn, []).append((t, d, seq & 0x3FFFFFFF, ack & 0x3FFFFFFF))
    return {names[c]: v for c, v in dgrams.items() if c in names}


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, int(q * len(v)))] if v else float('nan')


def transport(dg, skip=5.0):
    t0 = dg[0][0] + skip
    after, turn, gaps = [], [], []
    last_down = None
    downs = [(t, ack) for t, d, _, ack in dg if d == 1]
    j = 0
    for t, d, seq, _ in dg:
        if d == 1:
            if last_down is not None and t >= t0:
                gaps.append(t - last_down)
            last_down = t
            continue
        if t < t0 or last_down is None:
            continue
        after.append(t - last_down)
        while j < len(downs) and downs[j][0] < t:
            j += 1
        k = j
        while k < len(downs) and downs[k][1] < seq:
            k += 1
        if k < len(downs):
            turn.append(downs[k][0] - t)
    ms = lambda v: f'{1000 * statistics.median(v):5.1f}' if v else '  -  '
    return (f'after server packet median {ms(after)} ms (under 2 ms: {sum(a < 0.002 for a in after) / max(1, len(after)):.2f}); '
            f'turnaround median {ms(turn)} ms, p10 {1000 * pct(turn, 0.1):5.1f}, p90 {1000 * pct(turn, 0.9):5.1f}; '
            f'server packet interval {ms(gaps)} ms; commands {len(after)}')


def processing(recs, at):
    """Over the victim's records before the restart spawn (after its first spawn): commands in a frame with its client
    frame, and frames with several commands."""
    first = r8.spawns(recs)[0]
    frames = {}
    for f, _, fn, _, _ in recs[first:at]:
        frames.setdefault(f, []).append(fn)
    cmd = [f for f, v in frames.items() if 'cmd' in v]
    together = sum('ucd' in frames[f] for f in cmd)
    multi = sum(frames[f].count('cmd') > 1 for f in cmd)
    return f'command frames {len(cmd)}: with its update {together / max(1, len(cmd)):.2f}, with 2+ commands {multi / max(1, len(cmd)):.2f}'


def respawn(recs, at):
    first_cmd = next(r for r in recs[at:] if r[2] == 'cmd')
    posts = [r for r in recs[at:at + 60] if r[2] == 'post'][:4]
    return (f'restart spawn frame {recs[at][0]} t {recs[at][1]:.3f}; first command fixangle {first_cmd[3]["fix"]}; '
            f'PostThink yaw/blend ' + ' '.join(f'{round(r[3]["ang"][1])}/{r[3]["bl0"]}' for r in posts))


def head_box(game_data):
    b = open(os.path.join(game_data, 'cstrike/models/player/urban/urban.mdl'), 'rb').read()
    nh, hi = struct.unpack_from('<2i', b, 156)
    for k in range(nh):
        bone, group = struct.unpack_from('<2i', b, hi + 32 * k)
        if group == 1:
            mn, mx = struct.unpack_from('<3f', b, hi + 32 * k + 8), struct.unpack_from('<3f', b, hi + 32 * k + 20)
            return bone, [(a + c) / 2 for a, c in zip(mn, mx)]
    raise SystemExit('no head hitbox in urban.mdl')


def head_centre(bones, bone, c):
    m = bones[12 * bone:12 * bone + 12]
    return [m[4 * r] * c[0] + m[4 * r + 1] * c[1] + m[4 * r + 2] * c[2] + m[4 * r + 3] for r in range(3)]


def local(p, org, yaw):
    dx, dy, dz = (p[i] - org[i] for i in range(3))
    y = math.radians(yaw)
    return [dx * math.cos(y) + dy * math.sin(y), -dx * math.sin(y) + dy * math.cos(y), dz]


def number(run, name):
    for line in open(os.path.join(run, f'probe-{name}.jsonl')):
        r = json.loads(line)
        if r.get('name') == 'ServerData':
            return int(r8.re.search(r'playernum: (\d+)', r['debug']).group(1)) + 1
    raise SystemExit(f'{run}: no ServerData in probe-{name}.jsonl')


def hitboxes(run, victim, shooter, box):
    """At each press of the shooter's attack (IN_ATTACK in its command, usercmd buttons at byte 30), the victim's bones
    as last set up (C caches bones per pose, `mod_studio.c:377`, so a shot may reuse an earlier setup; the victim
    stands still for seconds before each shot), else the next setup: its yaw, blend and head hitbox centre."""
    path = os.path.join(run, 'spy', 'calllog.jsonl')
    path = path if os.path.exists(path) else os.path.join(run, 'anim-trace.jsonl')
    me, out, held, pending, last, now = f'{shooter}.', [], False, None, None, 0.0

    def line(t, j):
        a = j['a']
        h = local(head_centre(a['bones'], *box), a['org'], a['ang'][1])
        return (f'shot t {t:7.2f} (bones of t {j.get("t", j.get("ft", 0.0)):7.2f}): yaw {a["ang"][1]:7.1f} seq {a["seq"]} blend {a["bl"][0]:3}, '
                f'head at [{h[0]:5.1f},{h[1]:5.1f},{h[2]:5.1f}]')
    for raw in open(path):
        if raw.startswith('{"k":"frame"'):
            now = json.loads(raw)['t']
        elif '"dll.CmdStart"' in raw:
            j = json.loads(raw)
            if str(j['a'].get('e', '')).startswith(me) and 'cmd' in j['a']:
                attack = bool(bytes.fromhex(j['a']['cmd'])[30] & 1)
                if attack and not held:
                    if last is not None:
                        out.append(line(j['t'], last))
                    else:
                        pending = j['t']
                held = attack
        elif '"blend.SetupBones"' in raw:
            j = json.loads(raw)
            if j['a']['e'] != victim:
                continue
            j['ft'] = now  # nested spy lines carry no time: the frame's
            last = j
            if pending is not None:
                out.append(line(pending, j))
                pending = None
    return out


def browser(run):
    """A run of e2e/s4/browser.sh with TRACE=1 T_PROBE=1: the browser's transport and, for each of its spawns (the
    first is the commencing restart: the browser waits as an observer until then), where it ran, the player's first
    record after it, and fixangle at its next command (1: that command's view was ignored, as its client frame with the
    new angles had not been built yet)."""
    ref = dict(l.strip().split('=', 1) for l in open(os.path.join(run, 'run.txt')) if '=' in l)
    print(f'== {os.path.basename(run.rstrip("/"))}: {ref["server"][:24]}')
    for name, dg in sorted(connections(capture(os.path.join(run, 'capture.cap'))).items()):
        print(f'  transport {name:10}: {transport(dg)}')
    t = number(run, 't')
    path = os.path.join(run, 'spy', 'calllog.jsonl')
    path = path if os.path.exists(path) else os.path.join(run, 'anim-trace.jsonl')
    players = {int(str(json.loads(l)['a']['e']).split('.')[0]) for l in open(path) if '"dll.CmdStart"' in l}
    for p in sorted(players - {t}):
        recs = r8.records(run, p)
        found = r8.spawns(recs)
        print(f'  player {p}: {processing(recs, len(recs))}')
        for i in found:
            f = recs[i][0]
            where = 'in its command' if recs[i][2] == 'post' else 'in StartFrame'
            nxt = next((r for r in recs[i:] if r[2] == 'cmd'), None)
            fix = nxt[3]['fix'] if nxt else '-'
            post = next((r for r in recs[i:] if r[2] == 'post' and r is not recs[i]), None)
            yaw = f'{round(post[3]["ang"][1])}/{post[3]["bl0"]}' if post else '-'
            print(f'    spawn seen frame {f} t {recs[i][1]:7.2f} {where}, first record {recs[i][2]}: next command fixangle {fix}, '
                  f'next PostThink yaw/blend {yaw}')


def main(runs):
    box = head_box(os.environ['GAME_DATA']) if os.environ.get('GAME_DATA') else None
    for run in runs:
        ref = dict(l.strip().split('=', 1) for l in open(os.path.join(run, 'reference.txt')) if '=' in l)
        print(f'== {os.path.basename(run.rstrip("/"))}: {ref["server"][:20]}, probe_args "{ref.get("probe_args", "")}", '
              f'defer_send {ref.get("defer_send", "0")}')
        for name, dg in sorted(connections(capture(os.path.join(run, 'capture.cap'))).items()):
            print(f'  transport {name:8}: {transport(dg)}')
        recs = r8.records(run)
        at = r8.respawn(recs)
        print(f'  processing: {processing(recs, at)}')
        print(f'  respawn: {respawn(recs, at)}')
        if box:
            for s in hitboxes(run, r8.victim_number(run), number(run, 'shooter'), box):
                print(f'  hitbox {s}')
        out = subprocess.run([sys.executable, os.path.join(HERE, '..', 's4', 'head-aim-summary.py'), run], capture_output=True, text=True).stdout
        heads = [l.split(':')[0].strip() for l in out.splitlines() if l.strip().startswith('window') and l.rstrip().endswith('head')]
        print(f'  headshots: {", ".join(heads) or "none"}')


if __name__ == '__main__':
    assert local([1, 0, 0], [0, 0, 0], 90) == [math.cos(math.radians(90)), -1.0, 0]
    if sys.argv[1:2] == ['--browser']:
        for r in sys.argv[2:]:
            browser(r)
    else:
        main(sys.argv[1:])
