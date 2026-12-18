#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R8 (review M3, 9.3): the victim's blending[0] and origin as the shooter received them, around the respawn at
# the round restart, from a combat run's probe log (e2e/s4/combat.sh, head-aim.sh). The delta table's field numbers
# map to names through the engine's entity field table (crates/csrs-delta/src/layout.rs, net_encode.c ent_fields).
# Usage: e2e/s4r/respawn-blend.py <run dir> [updates after the respawn, default 6]
import json, re, sys, os
run = sys.argv[1]; after = int(sys.argv[2]) if len(sys.argv) > 2 else 6
src = open(os.path.join(os.path.dirname(__file__), '../../crates/csrs-delta/src/layout.rs')).read()
ent = src[src.index('let mut fields: Vec<&str> = vec![\n        "entityType"'):]
names = re.findall(r'"([^"]+)"', ent[:ent.index('];')])
def lines(p):
    return [json.loads(l) for l in open(p)]
victim = None
for r in lines(os.path.join(run, 'probe-victim.jsonl')):
    if r.get('name') == 'ServerData':
        victim = int(re.search(r'playernum: (\d+)', r['debug']).group(1)) + 1
        break
table = []  # EntityStatePlayer wire fields, in order: engine field index
state = {}
seen = []
for r in lines(os.path.join(run, 'probe-shooter.jsonl')):
    if r.get('name') == 'DeltaTable' and 'table: EntityStatePlayer' in r['debug']:
        table.append(int(re.search(r'raw_info: (\d+)', r['debug']).group(1)))
    if r.get('name') != 'PacketEntities':
        continue
    for m in re.finditer(r'\((\d+), Delta \{ baseline: [^,]*, entity_type: [^,]*, table: Some\(EntityStatePlayer\), sent: \[(.*?)\] \}', r['debug']):
        if int(m.group(1)) != victim:
            continue
        for s in re.finditer(r'index: (\d+), raw: [US]\((-?\d+)\)', m.group(2)):
            state[names[table[int(s.group(1))]]] = int(s.group(2))
        seen.append((r['t'], dict(state)))
# The respawn: the largest jump of the sent origin (raw units).
def org(s):
    return [s.get(f'origin[{k}]', 0) for k in range(3)]
jumps = [(max(abs(a - b) for a, b in zip(org(seen[i][1]), org(seen[i - 1][1]))), i) for i in range(1, len(seen))]
_, at = max(jumps)
print(f'{run}: victim entity {victim}; respawn at t={seen[at][0]:.3f}')
for t, s in seen[max(0, at - 1):at + after]:
    print(f'  t={t:8.3f} blending[0]={s.get("blending[0]")} gaitsequence={s.get("gaitsequence")} origin(raw)={org(s)} angles(raw)={[s.get(f"angles[{k}]") for k in range(3)]}')
