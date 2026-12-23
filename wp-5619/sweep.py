#!/usr/bin/env python3
# sweep.py <kiln++> <out.tsv> <level or -> [form] : the unheld-variable check over tests/conformance/**/*.cpp
import sys, os, re, subprocess, tempfile, shlex
from concurrent.futures import ThreadPoolExecutor
K, OUT, LV = sys.argv[1:4]; FORM = sys.argv[4] if len(sys.argv) > 4 else ''
W = '$B/worktrees/wp-5619/tests/conformance'
files = sorted(os.path.join(d, f) for d, _, fs in os.walk(W) for f in fs if f.endswith('.cpp'))
SUB = {'%{gcc_toolchain}': '$B/gcc16/usr/local', '%{libcxx_modules}': '/usr/lib/llvm-22/share/libc++/v1'}
def one(f):
    src = open(f, errors='replace').read(); std = 'c++26'; args = []; mods = []
    for l in src.splitlines():
        m = re.match(r'\s*//@ (std|args|module|pch):\s*(.*)', l)
        if not m: continue
        k, v = m.groups()
        for a, b in [*SUB.items(), ('%{test_dir}', os.path.relpath(os.path.dirname(f), '$B/worktrees/wp-5619'))]: v = v.replace(a, b)
        if k == 'std': std = v.split()[0]
        elif k == 'args':
            try: args += shlex.split(v)
            except ValueError: args += v.split()
        elif k == 'module':
            n, _, p = v.strip().partition('='); mods.append(f'-fmodule-file={n}=' + os.path.join(os.path.dirname(f), p))
    if LV != '-': args.append('-fclang-compat=' + LV)
    t = tempfile.mktemp(prefix='uh', dir='$T')
    env = dict(os.environ, KILN_UNHELD=t, KILN_X5619=FORM)
    try:
        r = subprocess.run([K, '-std=' + std, *args, *mods, '-w', '-fsyntax-only', f], cwd='$B/worktrees/wp-5619',
            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=170); rc = r.returncode
    except subprocess.TimeoutExpired: rc = 'timeout'
    txt = open(t).read() if os.path.exists(t) else ''
    if os.path.exists(t): os.unlink(t)
    return os.path.relpath(f, W), rc, txt
n = noreport = witherr = tot = 0
with ThreadPoolExecutor(8) as ex, open(OUT, 'w') as o:
    for f, rc, txt in ex.map(one, files):
        n += 1
        if 'UNHELD-TOTAL' not in txt: noreport += 1; o.write(f'NOREPORT\t{f}\trc={rc}\n'); continue
        err = 'errors=true' in txt; witherr += err
        for l in txt.splitlines():
            if l.startswith('UNHELD\t'): tot += 1; o.write(f'{f}\t{"ERR" if err else "ok"}\t' + l[7:] + '\n')
print(f'files={n} no-report={noreport} with-errors={witherr} clean={n-noreport-witherr} unheld={tot}')
