#!/usr/bin/env python3
"""grid.py DIR HEAD BASE [JOBS]: every *.cpp in DIR, one program per compiler run, at levels 22 and 19: head, base, clang and g++.
HEAD, BASE: a kiln++ (its name must be kiln++). A program may start with a line `// flags: ...` (default -std=c++20).
Prints each program where the head differs from clang or from the base, then the sums. A program whose BASE answer is a crash, a timeout or a
set-up error (file not found, unknown argument) counts as "no answer", never as equal."""
import collections, glob, os, re, subprocess as S, sys
from concurrent.futures import ThreadPoolExecutor as T
d, head, base = sys.argv[1:4]; jobs = int(sys.argv[4]) if len(sys.argv) > 4 else 4
SETUP = re.compile(r'file not found|no such file|unknown argument|unsupported option|cannot read the predefined', re.I)
def run(cmd):
    try: r = S.run(['nice', '-n', '10'] + cmd, capture_output=True, text=True, errors='replace', timeout=60)
    except S.TimeoutExpired: return 'timeout'
    if r.returncode < 0 or r.returncode > 1 or 'internal compiler error' in r.stderr: return 'crash'
    if r.returncode and SETUP.search(r.stderr): return 'setup'
    return 'reject' if r.returncode else 'accept'
def one(x):
    f, l = x; m = re.match(r'// flags: (.*)', open(f, errors='replace').readline()); fl = m[1].split() if m else ['-std=c++20']
    c = fl + ['-fsyntax-only', f]; k = [f'-fclang-compat={l}']  # KILN_ORACLE is read by `xtask test` only
    return f, l, run([head] + k + c), run([base] + k + c), run([f'clang++-{l}'] + c), run([os.environ.get('KILN_GCC', 'g++')] + c)
n = collections.Counter(); fs = sorted(glob.glob(d + '/*.cpp'))
with T(jobs) as p:
    for f, l, h, b, c, g in p.map(one, [(f, l) for l in (22, 19) for f in fs]):
        n['runs', l] += 1
        if b in ('crash', 'timeout', 'setup'): n[f'base has no answer ({b})', l] += 1
        if h in ('crash', 'timeout', 'setup'): n[f'HEAD {h}', l] += 1
        if h == b == c: n['head = base = clang', l] += 1; continue
        w = 'cured' if h == c else 'WORSE THAN THE BASE' if b == c else 'as the base, not as clang' if h == b else 'other'
        n[w, l] += 1; print(f'{l} {os.path.basename(f)}: head {h}, base {b}, clang {c}, g++ {g}: {w}')
for (w, l), c in sorted(n.items(), key=lambda x: (-x[0][1], x[0][0])): print(l, c, w)
if not fs: sys.exit('no program in ' + d)
