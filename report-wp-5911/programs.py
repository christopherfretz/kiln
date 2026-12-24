#!/usr/bin/env python3
"""The programs of WP-5911 that use libstdc++, compiled against one libstdc++ 13, one compiler run per program.

  programs.py CHECKOUT --kiln KILN++ --work DIR --out FILE.jsonl --run|--compile-only
              [--lib-flag=FLAG ...] [--gxx-include DIR ...] [--gxx g++-13] [--llvm PATTERN] [--jobs 4]
  programs.py CHECKOUT --table FILE.jsonl

CHECKOUT holds the programs: tests/header-use/*.cpp and tests/conformance/*/gnu23-*.cpp. Each is compiled with its own //@ args line
(-std=gnu++23 -fPIC). --run links and runs it and compares with its expected output; --compile-only compiles with -c.
The library options are those of headers.py. The table has one row per header that a program includes."""
import argparse, collections, concurrent.futures as cf, glob, json, os, re, resource, shlex, subprocess
p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument('checkout'); p.add_argument('--table')
for a in ('kiln', 'work', 'out'): p.add_argument('--' + a)
p.add_argument('--run', action='store_true'); p.add_argument('--compile-only', action='store_true')
p.add_argument('--lib-flag', action='append', default=[]); p.add_argument('--gxx-include', action='append', default=[])
p.add_argument('--gxx', default='g++-13'); p.add_argument('--llvm', default='/usr/lib/llvm-{}'); p.add_argument('--jobs', type=int, default=4)
o = p.parse_args(); W = ('k22', 'k19', 'c22', 'c19', 'g13'); root = os.path.abspath(o.checkout)
progs = sorted(glob.glob(root + '/tests/header-use/*.cpp') + glob.glob(root + '/tests/conformance/*/gnu23-*.cpp'))
name = lambda f: os.path.basename(f)[:-4]
def limit(): resource.setrlimit(resource.RLIMIT_AS, (8 << 30, 8 << 30))
def compiler(w):
    if w == 'g13': return [o.gxx] + (['-nostdinc', '-nostdinc++'] if o.gxx_include else []) + [y for d in o.gxx_include for y in ('-isystem', d)], {}
    level = w[1:]; flags = ['--target=x86_64-unknown-linux-gnu', *o.lib_flag]
    return ([os.path.abspath(o.kiln), f'-fclang-compat={level}', *flags], {'KILN_LLVM_DIR': o.llvm.format(level)}) if w[0] == 'k' else ([f'clang++-{level}', *flags], {})
def expected(src, text):
    m = re.search(r'^//@ stdout-file: (\S+)', text, re.M)
    if m: return open(os.path.join(os.path.dirname(src), m[1])).read()
    return ''.join(l + '\n' for l in re.findall(r'^//@ stdout: ?(.*)$', text, re.M))
def job(x):
    src, w = x; text = open(src).read(); a = re.search(r'^//@ args: (.*)', text, re.M); cmd, env = compiler(w); env = {**os.environ, **env}
    args = [t for t in shlex.split(a[1]) if w != 'g13' or not t.startswith('-stdlib=')]; out = os.path.abspath(f'{o.work}/{name(src)}.{w}')
    if o.compile_only: args = [t for t in args if not t.startswith(('-Wl,', '-l'))] + ['-c']
    d = {'p': name(src), 'w': w, 'clang-skip': bool(re.search(r'^//@ skip\(clang\)', text, re.M))}
    try:
        c = subprocess.run(['nice', '-n', '15', *cmd, *args, src, '-o', out], capture_output=True, text=True, errors='replace', timeout=300, preexec_fn=limit, env=env)
        d['rc'] = c.returncode
        if c.returncode: d['message'] = next((l for l in c.stderr.splitlines() if 'error' in l), c.stderr[:300])
        elif o.run:
            r = subprocess.run([out], capture_output=True, text=True, errors='replace', timeout=120, stdin=subprocess.DEVNULL)
            d['run'], d['same'] = r.returncode, r.stdout == expected(src, text)
    except subprocess.TimeoutExpired: d['rc'] = 'timeout'
    if os.path.exists(out): os.unlink(out)
    return d
if not o.table:
    if o.run == o.compile_only: p.error('give --run or --compile-only')
    os.makedirs(o.work, exist_ok=True); J = [(s, w) for s in progs for w in W]; print(len(progs), 'programs,', len(J), 'runs', flush=True)
    with open(o.out, 'w') as f, cf.ThreadPoolExecutor(o.jobs) as ex:
        for d in ex.map(job, J): f.write(json.dumps(d) + '\n')
    print('finished'); raise SystemExit
R = {(d['p'], d['w']): d for d in map(json.loads, open(o.table))}
def ok(q, w): d = R[q, w]; return None if d['rc'] not in (0, 1) else d['rc'] == 0 and ('run' not in d or (d['run'] == 0 and d['same']))
P = [name(s) for s in progs]; inc = collections.defaultdict(list); about = collections.defaultdict(list)
for s in progs:
    t = open(s).read()
    for h in sorted(set(re.findall(r'^\s*#\s*include\s*<([^>]+)>', t, re.M))): inc[h].append(name(s))
    for h in set(re.findall(r'<([^>]+)>', t.split('\n', 1)[0])): about[h].append(name(s))
def cell(qs, w):
    a = [ok(q, w) for q in qs]; return f'{a.count(True)} of {len(qs)}' + (f', {a.count(None)} without an answer' if None in a else '')
print('| header | programs that include it | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | a program about it |\n|---|---|---|---|---|---|---|---|')
print(f'| all programs | {len(P)} | ' + ' | '.join(cell(P, w) for w in W) + ' | |')
for h in sorted(inc, key=lambda h: ('/' in h, not h.startswith('experimental/'), h)):
    print(f'| `<{h}>` | {len(inc[h])} | ' + ' | '.join(cell(inc[h], w) for w in W) + f' | `{(sorted(about.get(h, [])) or sorted(inc[h], key=lambda q: sum(q in v for v in inc.values())))[0]}` |')
bad = [(q, w) for q in P for w in W if not ok(q, w) and not (w[0] == 'c' and R[q, w]['clang-skip'])]
print('\nNot passed, apart from clang on programs with a `skip(clang)` line: ' + (', '.join(f'`{q}` ({w})' for q, w in bad) or 'none') + '.')
