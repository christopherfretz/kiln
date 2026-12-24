#!/usr/bin/env python3
"""usage: run.py OUT.jsonl [--set core|all|plain] [--prefix P] [--compilers a,b] [--std c++20] [--ids FILE]
One program per compiler run. Each cell and compiler: friend -O0, friend -O2, hard, control friend -O0, control hard.
Resumes: results already in OUT are not run again (missing results, `T`, are)."""
import sys, os, json, subprocess, resource, tempfile, shutil, argparse, threading
from concurrent.futures import ThreadPoolExecutor
import gen
# the seven compilers: set KILN22 / KILN19 to a wrapper that adds -fclang-compat=22 / 19
E = lambda v, d: os.environ.get(v, d).split()
CC = {'k22': E('KILN22', 'kiln++ -fclang-compat=22'), 'k19': E('KILN19', 'kiln++ -fclang-compat=19'), 'c22': E('CLANG22', 'clang++-22'), 'c19': E('CLANG19', 'clang++-19'),
      'g13': E('GXX13', 'g++-13'), 'g14': E('GXX14', 'g++-14'), 'g16': E('GXX16', 'g++-16')}
ap = argparse.ArgumentParser(); ap.add_argument('out'); ap.add_argument('--set', default='core'); ap.add_argument('--prefix', default='')
ap.add_argument('--compilers', default=','.join(CC)); ap.add_argument('--std', default='c++20'); ap.add_argument('--ids'); ap.add_argument('--jobs', type=int, default=4)
A = ap.parse_args(); os.nice(15)
def lim(): resource.setrlimit(resource.RLIMIT_AS, (8388608 * 1024,) * 2)
def sh(cmd, t):
    try: p = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=t, preexec_fn=lim)
    except subprocess.TimeoutExpired: return 'T', ''
    return p.returncode, p.stderr.decode(errors='replace')
def core(c):
    r, col, f = c['row'], c['col'], c['loser']
    if A.set == 'all' or r == 'plain.adl': return True
    return f == 'targ' or col in ('val', 'lref', 'cref', 'builtin', 'zero') or (f == 'param' and col == 'base')
todo = [c for c in gen.cells(A.prefix) if 'na' not in c and core(c)]
if A.ids: ids = set(open(A.ids).read().split('\n')); todo = [c for c in todo if c['id'] in ids]
done = set()
if os.path.exists(A.out):
    for l in open(A.out):
        j = json.loads(l)
        if 'T' not in j['r'].values(): done.add((j['id'], j['cc']))
lock = threading.Lock(); outf = open(A.out, 'a'); n = [0]
tmp = tempfile.mkdtemp(prefix='wp5912')
def job(a):
    c, cc = a; d = tempfile.mkdtemp(dir=tmp); r = {}; err = {}
    for k, prog, o, kind in (('f0', 'friend', '-O0', 'run'), ('f2', 'friend', '-O2', 'run'), ('h', 'hard', '-O0', 'hard'), ('cf', 'cfriend', '-O0', 'run'), ('ch', 'chard', '-O0', 'hard')):
        if not c.get(prog): continue
        src = f'{d}/{prog}.cpp'; open(src, 'w').write(c[prog])
        if kind == 'run':
            rc, e = sh(CC[cc] + [f'-std={A.std}', o, src, '-o', f'{d}/a'], 120)
            if rc in ('T', 137, -9): r[k] = 'T'
            elif rc: r[k] = 'E'; err[k] = next((l for l in e.split('\n') if 'error' in l), e[:200])[:300]
            else:
                x, _ = sh([f'{d}/a'], 20); r[k] = x if x != -9 else 'T'
        else:
            rc, e = sh(CC[cc] + [f'-std={A.std}', o, '-S', src, '-o', '/dev/null'], 120)
            if rc in ('T', 137, -9): r[k] = 'T'
            elif 'error' in e and any('HARD' in l and 'error' in l for l in e.split('\n')): r[k] = 'I'
            elif rc: r[k] = 'E'; err[k] = next((l for l in e.split('\n') if 'error' in l), e[:200])[:300]
            else: r[k] = 'N'
    shutil.rmtree(d)
    with lock:
        outf.write(json.dumps({'id': c['id'], 'cc': cc, 'std': A.std, 'r': r, 'err': err, 'want': c['want']}) + '\n'); outf.flush(); n[0] += 1
        if n[0] % 200 == 0: print(n[0], len(jobs), flush=True)
jobs = [(c, cc) for c in todo for cc in A.compilers.split(',') if (c['id'], cc) not in done]
print('cells', len(todo), 'jobs', len(jobs), flush=True)
with ThreadPoolExecutor(A.jobs) as ex: list(ex.map(job, jobs))
os.rmdir(tmp); print('done', flush=True)
