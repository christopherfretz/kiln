#!/usr/bin/env python3
"""Runs the llvmtally harness over LLVM lib/Support + lib/IR (top-level .cpp).
usage: llvmtally_run.py <harness-bin> <outdir> [--only SUBSTR] [--jobs N] [--sanity-every K]"""
import json, shlex, subprocess, sys, os
from concurrent.futures import ThreadPoolExecutor
binp, outdir = sys.argv[1], sys.argv[2]
only = None; jobs = 2; every = 8
a = sys.argv[3:]
while a:
    if a[0] == '--only': only = a[1]; a = a[2:]
    elif a[0] == '--jobs': jobs = int(a[1]); a = a[2:]
    elif a[0] == '--sanity-every': every = int(a[1]); a = a[2:]
    else: sys.exit('bad arg ' + a[0])
cdb = json.load(open('/build/llvmtally/build/compile_commands.json'))
def pick(e, lib):
    f = e['file']; k = f'/lib/{lib}/'
    return k in f and '/' not in f.split(k)[1] and f.endswith('.cpp')
tus = [(lib, e) for lib in ('Support', 'IR') for e in cdb if pick(e, lib)]
tus.sort(key=lambda t: (t[0], t[1]['file']))
if only: tus = [t for t in tus if only in t[1]['file']]
def args_of(cmd):
    w = shlex.split(cmd)[1:]
    out = []; i = 0
    while i < len(w):
        if w[i] == '-o': i += 2; continue
        if w[i] == '-c': i += 1; continue
        out.append(w[i]); i += 1
    return ['-fsyntax-only'] + out
def run(ix):
    n, (lib, e) = ix
    base = os.path.basename(e['file'])[:-4]
    out = os.path.join(outdir, f'{lib}__{base}.json')
    tv = os.path.join(outdir, f'{lib}__{base}.time')
    sanity = '2' if (n % every == 0) else '0'
    cmd = ['/usr/bin/time', '-v', '-o', tv, binp, '--dir', e['directory'], '--file', e['file'],
           '--out', out, '--sanity', sanity, '--'] + args_of(e['command'])
    r = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    if r.returncode != 0 or not os.path.exists(out):
        with open(out, 'w') as f:
            f.write(json.dumps({'file': e['file'], 'parse_ok': False, 'errors': -2,
                                'first_error': 'harness rc=%d: %s' % (r.returncode, r.stderr[-400:])}) + '\n')
    print(lib, base, r.returncode, flush=True)
with ThreadPoolExecutor(jobs) as ex:
    list(ex.map(run, enumerate(tus)))
