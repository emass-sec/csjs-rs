# SPDX-License-Identifier: GPL-3.0-or-later
"""Re-runs the exact compile commands of selected engine files with -S (scripts/build-ref.sh engine).
Reads the `waf build -v` log, where each compile command is printed as a Python list. Writes the
compiler's assembly to <out>/asm/ and one line per file to <out>/flags.txt. Nothing is disassembled.
Usage (inside the build container): python3 waf-asm.py <build.log> <build dir> <out dir>"""
import ast
import os
import re
import subprocess
import sys

# Every C file waf compiles; the census groups them (refs/fp-census.py).
log, build, out = sys.argv[1:4]
done = set()
with open(log, errors="replace") as f:
    for line in f:
        m = re.search(r"(\[\'[^\]]*\'-c\'[^\]]*\])", line)
        if not m:
            continue
        try:
            cmd = ast.literal_eval(m.group(1))
        except (ValueError, SyntaxError):
            continue
        src = [x for x in cmd if x.endswith(".c")]
        name = os.path.basename(src[-1]) if src else ""
        if not name or name in done:
            continue
        target = os.path.join(out, "asm", os.path.relpath(src[-1], "..").replace("../", "") + ".s")
        os.makedirs(os.path.dirname(target), exist_ok=True)
        if "-o" in cmd:
            i = cmd.index("-o")
            cmd[i + 1] = target
        else:  # waf writes the output as one argument: -o/path/file.o
            cmd = [("-o" + target) if x.startswith("-o") and len(x) > 2 else x for x in cmd]
        cmd = [x for x in cmd if x != "-c"]
        subprocess.run(cmd + ["-S"], cwd=build, check=True)
        done.add(name)
        if name in ("pm_trace.c", "xash3d_mathlib.c"):
            with open(os.path.join(out, "flags.txt"), "a") as fl:
                fl.write(f"{name}: {' '.join(x for x in cmd if x.startswith(('-m', '-f', '-O')) and not x.startswith('-fdiagnostics'))}\n")
with open(os.path.join(out, "flags.txt"), "a") as fl:
    fl.write(f"{len(done)} assembly files\n")
