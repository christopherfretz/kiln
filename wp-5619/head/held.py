#!/usr/bin/env python3
# held.py <kiln++> <level or -> [worktree] : KILN_VERIFY_HELD_VARS=1 over every tests/conformance/**/*.cpp (syntax only).
# Prints each finding and a summary; exit 1 if there is one. A unit with errors is not checked.
import sys, os, re, subprocess, shlex
from concurrent.futures import ThreadPoolExecutor
K, LV = os.path.realpath(sys.argv[1]), sys.argv[2]; R = sys.argv[3] if len(sys.argv) > 3 else '$B/worktrees/wp-5619'
W = R + '/tests/conformance'
files = sorted(os.path.join(d, f) for d, _, fs in os.walk(W) for f in fs if f.endswith('.cpp'))
SUB = {'%{gcc_toolchain}': '$B/gcc16/usr/local', '%{libcxx_modules}': '/usr/lib/llvm-22/share/libc++/v1'}
def one(f):
    src = open(f, errors='replace').read(); std = 'c++26'; args = []; mods = []
    for l in src.splitlines():
        m = re.match(r'\s*//@ (std|args|module|pch):\s*(.*)', l)
        if not m: continue
        k, v = m.groups()
        for a, b in [*SUB.items(), ('%{test_dir}', os.path.relpath(os.path.dirname(f), R))]: v = v.replace(a, b)
        if k == 'std': std = v.split()[0]
        elif k == 'args':
            try: args += shlex.split(v)
            except ValueError: args += v.split()
        elif k == 'module':
            n, _, p = v.strip().partition('='); mods.append(f'-fmodule-file={n}=' + os.path.join(os.path.dirname(f), p))
    if LV != '-': args.append('-fclang-compat=' + LV)
    args += os.environ.get('EXTRA','').split()
    try: r = subprocess.run([K, '-std=' + std, *args, *mods, '-w', '-fsyntax-only', f], cwd=R, env=dict(os.environ, KILN_VERIFY_HELD_VARS='1'), stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=170)
    except subprocess.TimeoutExpired: return os.path.relpath(f, W), 'timeout', []
    return os.path.relpath(f, W), r.returncode, [l for l in r.stderr.decode(errors='replace').splitlines() if 'KILN_VERIFY_HELD_VARS' in l or 'panicked' in l]
files = [f for f in files if os.environ.get('ONLYF','') in f]
n = bad = clean = tot = 0
with ThreadPoolExecutor(6) as ex:
    for f, rc, hits in ex.map(one, files):
        n += 1; clean += rc == 0; tot += len(hits); bad += bool(hits)
        for h in hits: print(f, h[:220])
        if rc == 'timeout': print('TIMEOUT', f)
print(f'level={LV} files={n} accepted={clean} files-with-findings={bad} findings={tot}'); sys.exit(bool(tot))
