# SPDX-License-Identifier: GPL-3.0-or-later
# Independent check of manifest-v1.schema.json with Python jsonschema (see the crate README).
# Mounts: /s = this schema folder, /p = a folder of real manifests (manifest.json, manifest.scan.json, manifest.sets.json).
import json, sys, copy
from jsonschema import Draft202012Validator
schema = json.load(open('/s/manifest-v1.schema.json'))
Draft202012Validator.check_schema(schema)
v = Draft202012Validator(schema)
def errs(doc): return [e.message[:90] for e in v.iter_errors(doc)]
for name in ('/s/example-v1.json', '/p/manifest.json', '/p/manifest.scan.json', '/p/manifest.sets.json'):
    doc = json.load(open(name)); print(name, 'valid' if not errs(doc) else errs(doc)[:3])
ex = json.load(open('/s/example-v1.json'))
bad = {
 'format 2': lambda d: d.update(format=2),
 'no build': lambda d: d.pop('build'),
 'stored without size': lambda d: d['files']['cstrike/maps/de_example.bsp'].pop('stored_size'),
 'unknown storage': lambda d: d['files']['cstrike/maps/de_example.bsp'].update(stored='br'),
 'uppercase hash': lambda d: d['files']['valve/gfx.wad'].update(sha256='A'*64),
 'bad asset root': lambda d: d['files'].update({'other/x': {'size':1,'sha256':'4'*64}}),
 'hidden part': lambda d: d['files'].update({'valve/.x': {'size':1,'sha256':'4'*64}}),
 'backslash': lambda d: d['files'].update({'valve/a\\b': {'size':1,'sha256':'4'*64}}),
 'control char': lambda d: d['files'].update({'valve/a\x01b': {'size':1,'sha256':'4'*64}}),
 'unknown set': lambda d: d['sets'].update(extra=[]),
 'uppercase map': lambda d: d['maps'].update(DE_X={'files':[],'bytes':0}),
 'extra field': lambda d: d.update(extra=1),
}
ok = True
for what, f in bad.items():
    d = copy.deepcopy(ex); f(d); e = errs(d)
    print(('rejected ' if e else 'ACCEPTED ') + what); ok &= bool(e)
good = copy.deepcopy(ex); b = good['files']['cstrike/maps/de_example.bsp']; b.pop('stored'); b.pop('stored_size')
print('identity file without storage fields:', 'valid' if not errs(good) else errs(good)); ok &= not errs(good)
good = copy.deepcopy(ex); good['files']['valve/gfx/fonts/FiraSans-Regular.ttf'] = {'size':1,'sha256':'4'*64}
print('mixed-case font name:', 'valid' if not errs(good) else errs(good)); ok &= not errs(good)
sys.exit(0 if ok else 1)
