# SPDX-License-Identifier: GPL-3.0-or-later
"""Counts the floating-point instructions in the compiler's own assembly output of a reference build
(target/refs/<build>/asm/, written by scripts/build-ref.sh from the exact compile commands with -S).
Nothing is disassembled: these are the files the assembler turns into the library.

Usage: python3 -I refs/fp-census.py [--focus=a.c.s,b.c.s] <asm dir> [<asm dir> ...]  (prints Markdown)
The focus group (default: ReGameDLL's movement files) is counted separately from the whole build.

Classes (AT&T mnemonics, size suffixes stripped):
  x87-arith   x87 arithmetic that rounds to the x87 precision (fadd, fmul, fdiv, fsqrt, ...)
  x87-move    x87 loads, stores and integer conversions (fld, fstp, fild, fistp, ...): a store to a
              float or double in memory rounds, a load is exact
  x87-cmp     x87 compares (fcomi, fucomi, ...)
  x87-other   fchs, fabs, fxch, control word access, ...
  sse-scalar  SSE scalar arithmetic (addss, mulsd, sqrtss, ...)
  sse-packed  SSE packed arithmetic (addps, mulps, ...)
  sse-logic   SSE bit operations (andps, xorps, ...: sign and absolute value)
  sse-cvt     SSE conversions (cvtss2sd, cvttss2si, ...)
  sse-cmp     SSE compares (ucomiss, comisd, cmpltss, ...)
  fma         fused multiply-add (vfmadd...): must be absent
  libm-call   calls to C math functions (sqrt, sin, cos, atan2, ...)
"""
import collections
import os
import re
import sys

X87_ARITH = re.compile(r"^f(i?add|i?sub|i?subr|i?mul|i?div|i?divr|sqrt|sin|cos|sincos|ptan|patan|prem1?|rndint|scale|yl2x|yl2xp1|2xm1)p?[slt]?$")
X87_MOVE = re.compile(r"^f(ld|ldt|st|stp|ild|ist|istp|isttp|ld1|ldz|ldpi|ldl2e|ldl2t|ldlg2|ldln2|bld|bstp)[slqt]?$")
X87_CMP = re.compile(r"^f(u?com[ip]*p?|tst|xam|icom|icomp)[sl]?$")
X87_OTHER = re.compile(r"^f(chs|abs|xch|n?stcw|ldcw|n?stsw|free|incstp|decstp|wait|n?init|n?clex|n?stenv|ldenv|n?save|rstor|cmov\w+)$")
SSE_SCALAR = re.compile(r"^v?(add|sub|mul|div|sqrt|min|max|rcp|rsqrt|round)s[sd]$")
SSE_PACKED = re.compile(r"^v?(add|sub|mul|div|sqrt|min|max|rcp|rsqrt|round|hadd|hsub|addsub|dp)p[sd]$")
SSE_LOGIC = re.compile(r"^v?(and|andn|or|xor)p[sd]$")
SSE_CVT = re.compile(r"^v?cvt\w+$")
SSE_CMP = re.compile(r"^v?(u?comis[sd]|cmp\w*[sp][sd])$")
FMA = re.compile(r"^v?f(n?m(add|sub)|maddsub|msubadd)\d*\w*$")
LIBM = re.compile(r"^call[l]?\s+\*?(sqrtf?|sinf?|cosf?|tanf?|asinf?|acosf?|atanf?|atan2f?|powf?|expf?|logf?|log10f?|floorf?|ceilf?|fmodf?|fabsf?|roundf?|truncf?|sincosf?|hypotf?|rintf?|lrintf?|modff?)(@PLT|@GOT)?\b")
CLASSES = ["x87-arith", "x87-move", "x87-cmp", "x87-other", "sse-scalar", "sse-packed", "sse-logic", "sse-cvt", "sse-cmp", "fma", "libm-call"]


def classify(line):
    s = line.strip()
    if not s or s[0] in ".#" or s.endswith(":"):
        return None
    m = LIBM.match(s)
    if m:
        return "libm-call", m.group(1)
    op = s.split()[0]
    for name, rx in (("fma", FMA), ("x87-arith", X87_ARITH), ("x87-move", X87_MOVE), ("x87-cmp", X87_CMP), ("x87-other", X87_OTHER),
                     ("sse-scalar", SSE_SCALAR), ("sse-packed", SSE_PACKED), ("sse-logic", SSE_LOGIC), ("sse-cvt", SSE_CVT), ("sse-cmp", SSE_CMP)):
        if rx.match(op):
            return name, op
    return None


def census(path):
    """Per function (mangled name): Counter of classes, and the set of opcodes per class."""
    funcs = collections.defaultdict(collections.Counter)
    ops = collections.defaultdict(collections.Counter)
    cur = "(file scope)"
    with open(path, errors="replace") as f:
        for line in f:
            if re.match(r"^[A-Za-z_.$][\w.$]*:", line) and not line.startswith(".L"):
                cur = line.split(":")[0]
                continue
            c = classify(line)
            if c:
                funcs[cur][c[0]] += 1
                ops[c[0]][c[1]] += 1
    return funcs, ops


def main(args):
    movement = ["pm_shared/pm_shared.cpp.s", "pm_shared/pm_math.cpp.s", "pm_shared/pm_debug.cpp.s"]
    dirs = [a for a in args if not a.startswith("--focus=")]
    for a in args:
        if a.startswith("--focus="):
            movement = a[len("--focus="):].split(",")
    print("| Build | Scope | " + " | ".join(CLASSES) + " |")
    print("|---|---|" + "---:|" * len(CLASSES))
    detail = []
    for d in dirs:
        build = os.path.basename(os.path.dirname(os.path.abspath(d).rstrip("/")))
        total = collections.Counter()
        files = []
        for root, _, names in os.walk(d):
            for n in names:
                if n.endswith(".s"):
                    files.append(os.path.join(root, n))
        mv = collections.Counter()
        mv_funcs = {}
        mv_ops = collections.defaultdict(collections.Counter)
        for p in sorted(files):
            funcs, ops = census(p)
            c = sum(funcs.values(), collections.Counter())
            total += c
            rel = os.path.relpath(p, d)
            if rel in movement:
                mv += c
                for k, v in funcs.items():
                    mv_funcs[k] = v
                for k, v in ops.items():
                    mv_ops[k] += v
        print(f"| {build} | focus files ({', '.join(m.split('/')[-1][:-2] for m in movement)}) | " + " | ".join(str(mv[c]) for c in CLASSES) + " |")
        print(f"| {build} | whole library ({len(files)} files) | " + " | ".join(str(total[c]) for c in CLASSES) + " |")
        arith_funcs = sorted(k for k, v in mv_funcs.items() if v["x87-arith"])
        detail.append((build, mv_ops, arith_funcs, mv_funcs))
    for build, mv_ops, arith_funcs, mv_funcs in detail:
        print(f"\n**{build}**, focus files, opcodes per class:")
        for c in CLASSES:
            if mv_ops[c]:
                print(f"- {c}: " + ", ".join(f"{o} {n}" for o, n in mv_ops[c].most_common()))
        print(f"- functions with x87 arithmetic: {len(arith_funcs)} of {len(mv_funcs)}")
        moves = sorted(k for k, v in mv_funcs.items() if v["x87-move"] and not v["x87-arith"])
        print(f"- functions with x87 loads/stores but no x87 arithmetic: {len(moves)}" + (": " + ", ".join(moves[:40]) if moves and len(moves) <= 40 else ""))


if __name__ == "__main__":
    main(sys.argv[1:])
