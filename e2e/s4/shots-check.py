#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 M3 (task 6d): how many shots each attack press of e2e/s4/combat.sh's shooter should fire, predicted from the
client commands the server received, against the shots the shooter saw (its m4a1 clip in svc_clientdata). The game
checks the next-shot timer, fires and re-arms it (weapons.cpp ItemPostFrame; m4a1 cycle 0.0875 s, wpn_m4a1.cpp:203),
then decays the timer by the command's frametime, msec / 1000 (player.cpp:5459-5480, as SV_RunCmd sets it,
sv_pmove.c:928, 993). So the count depends only on the commands' msec values. "match" means the server ran each
command as the game's rule says; two runs can differ only where their commands differed. That variation comes from
the client: a probe's command timing follows the host's timers.

Usage: first dump the commands (the only ones with attack are the shooter's in combat.sh without DUEL):
  MOUNT="src=$GAME_DATA,dst=/data,readonly" scripts/cargo.sh run -q --release -p csrs-msg --example verify_capture -- \
    /src/private/s6d/<run>/capture.cap --delta-lst /data/cstrike/delta.lst --usercmds | grep '^cmd ' > private/s6d/<run>/usercmds.txt
then: shots-check.py private/s6d/<run>
"""
import sys, re, struct, importlib.util, os
HERE = os.path.dirname(os.path.abspath(__file__))
f32 = lambda x: struct.unpack('f', struct.pack('f', x))[0]
run = sys.argv[1]
presses = []; last = None
for l in open(f'{run}/usercmds.txt'):
    m = re.match(r'cmd (\d+) usercmd msec (\d+) .* buttons (0x[0-9a-f]+)', l)
    n, ms, b = int(m.group(1)), int(m.group(2)), int(m.group(3), 16)
    if b & 1:
        if last is not None and n == last + 1: presses[-1].append(ms)
        else: presses.append([ms])
        last = n
def sim(cmds, clip):
    t = f32(-1.0); shots = 0
    for ms in cmds:
        if t <= 0 and clip > 0:
            shots += 1; clip -= 1; t = f32(0.0875)
        t = f32(max(f32(t - f32(ms * 0.001)), -1.0))
    return shots, clip
spec = importlib.util.spec_from_file_location('w', os.path.join(HERE, 'weapons-compare.py')); w = importlib.util.module_from_spec(spec); spec.loader.exec_module(w)
clipseq = w.changes(f'{run}/probe-shooter.jsonl').get((22, 5), [])
starts = [12 + k * 0.5 for k in range(10)] + [80 + k * 0.5 for k in range(10)]
obs = [sum(1 for t, v in clipseq if s - 0.05 <= t < s + 0.45 and v < 30) for s in starts]
clip = 30; pred = []
for p in presses:
    s, clip = sim(p, clip); pred.append(s)
name = run.rstrip('/').split('/')[-1]
print(f"{name}: predicted {pred}\n{' ' * len(name)}  observed  {obs} -> {'match' if pred == obs else 'DIFFER'}")
sys.exit(0 if pred == obs else 1)
