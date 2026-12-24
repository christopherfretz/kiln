#!/usr/bin/env python3
"""Each header of a libstdc++ alone, `#include <h>`, one compiler run per header, dialect and action (WP-5911).

  headers.py --kiln KILN++ --work DIR --out FILE.jsonl --include DIR [--include DIR ...]
             [--group top,public,internal] [--std gnu++23,c++23] [--action=-fsyntax-only,-c]
             [--lib-flag=FLAG ...] [--gxx-include DIR ...] [--gxx g++-13] [--llvm PATTERN] [--jobs 4]

--include      a directory whose files are the headers: the library's include directory, then its target directory.
--lib-flag     passed to kiln and clang, to choose the library: --gcc-install-dir=..., or --sysroot=... and --gcc-toolchain=...
--gxx-include  for a library that is not g++'s own: g++ gets -nostdinc and these directories, in this order.
--llvm         directory of the LLVM tools for kiln, with {} for the level (default /usr/lib/llvm-{}).
Compilers: kiln at -fclang-compat=22 and 19, clang++-22, clang++-19, g++. All runs have -fPIC and an address limit of 8 GiB.
Groups: top = directly in the directory; internal = bits/, pstl/, 32/ (the 32-bit target), experimental/bits/, ext/pb_ds/detail/ and *.tcc; public = the rest."""
import argparse, concurrent.futures as cf, json, os, re, resource, subprocess, time
p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
for a in ('kiln', 'work', 'out'): p.add_argument('--' + a, required=True)
p.add_argument('--include', action='append', required=True)
p.add_argument('--group', default='top,public'); p.add_argument('--std', default='gnu++23,c++23'); p.add_argument('--action', default='-fsyntax-only,-c')
p.add_argument('--lib-flag', action='append', default=[]); p.add_argument('--gxx-include', action='append', default=[])
p.add_argument('--gxx', default='g++-13'); p.add_argument('--llvm', default='/usr/lib/llvm-{}'); p.add_argument('--jobs', type=int, default=4)
o = p.parse_args(); W = ('k22', 'c22', 'k19', 'c19', 'g13')
os.makedirs(o.work, exist_ok=True)
def limit(): resource.setrlimit(resource.RLIMIT_AS, (8 << 30, 8 << 30))
def compiler(w):
    if w == 'g13': return [o.gxx] + (['-nostdinc', '-nostdinc++'] if o.gxx_include else []) + [y for d in o.gxx_include for y in ('-isystem', d)], {}
    level = w[1:]; flags = ['--target=x86_64-unknown-linux-gnu', *o.lib_flag]
    return ([o.kiln, f'-fclang-compat={level}', *flags], {'KILN_LLVM_DIR': o.llvm.format(level)}) if w[0] == 'k' else ([f'clang++-{level}', *flags], {})
def headers():
    # a target directory inside the library's directory is one --include of its own: its files are taken from there, once
    own = [os.path.abspath(b) + '/' for b in o.include]; found = set()
    for b in own:
        for d, _, fs in os.walk(b):
            if not any(i != b and i.startswith(b) and (os.path.abspath(d) + '/').startswith(i) for i in own): found |= {os.path.relpath(os.path.join(d, f), b) for f in fs}
    return sorted(found)
def group(h):
    if '/' not in h: return 'top'
    return 'internal' if h.endswith('.tcc') or re.match(r'bits/|pstl/|32/|experimental/bits/|ext/pb_ds/detail/', h) else 'public'
def job(x):
    n, (h, w, std, action) = x; cmd, env = compiler(w); src, obj = f'{o.work}/h{n}.cpp', f'{o.work}/h{n}.o'
    open(src, 'w').write(f'#include <{h}>\n'); t = time.time()
    try:
        r = subprocess.run(['nice', '-n', '15', *cmd, f'-std={std}', '-fPIC', action, *(['-o', obj] if action == '-c' else []), src],
                           capture_output=True, text=True, timeout=180, preexec_fn=limit, env={**os.environ, **env}); rc, err = r.returncode, r.stderr
    except subprocess.TimeoutExpired: rc, err = 'timeout', ''
    for f in (src, obj):
        if os.path.exists(f): os.unlink(f)
    ms = [l for l in err.splitlines() if re.search(r'(warning|error): |panicked|terminated|Killed', l)]
    return {'h': h, 'group': group(h), 'w': w, 'std': std, 'action': action, 'rc': rc, 'messages': ms or ([err[:300]] if rc else []), 'seconds': round(time.time() - t, 2)}
hs = [h for h in headers() if group(h) in o.group.split(',')]
J = list(enumerate((h, w, s, a) for h in hs for s in o.std.split(',') for a in o.action.split(',') for w in W))
print(len(hs), 'headers,', len(J), 'runs', flush=True)
with open(o.out, 'w') as f, cf.ThreadPoolExecutor(o.jobs) as ex:
    for r in ex.map(job, J): f.write(json.dumps(r) + '\n')
print('finished')
