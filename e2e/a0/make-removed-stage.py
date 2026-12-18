#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build a variant of a staged asset tree for the A0.8 fallback test.

Usage: make-removed-stage.py <stage> <out> <map> <drop-from-map-set> <drop-from-manifest>

<out> gets hard links to the objects of <stage> (no copy) and a new manifest in which
<drop-from-map-set> is missing from <map>'s set (it stays a manifest file, so the loader's
server-precache fallback can still fetch it), and <drop-from-manifest> is missing from the
manifest entirely (only the engine's own in-band download can deliver it). The new build is
the old one plus one second, and m/latest.json points to it.
"""
import datetime
import json
import os
import shutil
import sys

stage, out, map_name, drop_set, drop_all = sys.argv[1:6]
if os.path.exists(out):
    shutil.rmtree(out)
shutil.copytree(os.path.join(stage, "a"), os.path.join(out, "a"), copy_function=os.link)
os.makedirs(os.path.join(out, "m"))
pointer = json.load(open(os.path.join(stage, "m", "latest.json")))
manifest = json.load(open(os.path.join(stage, pointer["manifest"])))

files = manifest["maps"][map_name]["files"]
for name in (drop_set, drop_all):
    if name not in files:
        sys.exit(f"{name} is not in the {map_name} set")
files.remove(drop_set)
del manifest["files"][drop_all]
for listed in manifest["sets"].values():
    if drop_all in listed:
        listed.remove(drop_all)
for entry in manifest["maps"].values():
    if drop_all in entry["files"]:
        entry["files"].remove(drop_all)
for entry in manifest["maps"].values():
    entry["bytes"] = sum(manifest["files"][n]["size"] for n in entry["files"])

build = datetime.datetime.strptime(manifest["build"], "%Y-%m-%dT%H:%M:%SZ") + datetime.timedelta(seconds=1)
manifest["build"] = build.strftime("%Y-%m-%dT%H:%M:%SZ")
key = "m/" + build.strftime("%Y%m%dT%H%M%SZ") + ".json"
json.dump(manifest, open(os.path.join(out, key), "w"), separators=(",", ":"))
json.dump({"build": manifest["build"], "format": 1, "manifest": key}, open(os.path.join(out, "m", "latest.json"), "w"), indent=2)
print(f"{out}: {key}; {drop_set} left out of {map_name}'s set; {drop_all} left out of the manifest")
