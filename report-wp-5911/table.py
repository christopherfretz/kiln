#!/usr/bin/env python3
"""Tables from the output of headers.py.  usage: table.py FILE.jsonl [FILE.jsonl ...]
yes = accepted with every action that was run, no = rejected with every one, -c no = rejected by -c alone. An exit code other than 0 and 1, and a timeout,
is `missing`: no answer. The counts come first, then one row per header."""
import collections, json, sys
W = ('k22', 'c22', 'k19', 'c19', 'g13'); NAME = dict(k22='kiln 22', c22='clang 22', k19='kiln 19', c19='clang 19', g13='g++ 13')
R = {}
for f in sys.argv[1:]:
    for l in open(f): r = json.loads(l); R[r['group'], r['h'], r['std'], r['w'], r['action']] = r
stds = sorted({k[2] for k in R}, key=lambda s: not s.startswith('gnu')); acts = sorted({k[4] for k in R}, reverse=True)
def cell(g, h, s, w):
    rc = {a: R[g, h, s, w, a]['rc'] for a in acts if (g, h, s, w, a) in R}
    if not rc: return '-'
    if any(c not in (0, 1) for c in rc.values()): return 'missing'
    bad = [a for a in rc if rc[a]]
    return 'yes' if not bad else 'no' if len(bad) == len(rc) else ', '.join(bad) + ' no'
def answer(c):
    k22, c22, k19, c19, g = c
    if 'missing' in c: return 'no answer from one of the compilers'
    if len(set(c)) == 1: return 'accepted by all five' if g == 'yes' else 'rejected by all five'
    if (k22, k19) == (c22, c19): return 'kiln as its clang at both levels; g++ differs' if k22 == k19 else 'kiln as its clang; the levels differ'
    if k22 == k19 == g == 'yes': return 'accepted by kiln and g++, rejected by a clang'
    return 'KILN REJECTS WHAT ITS CLANG ACCEPTS' if (k22 != 'yes' and c22 == 'yes') or (k19 != 'yes' and c19 == 'yes') else 'other'
hs = sorted({(k[0] != 'top', k[1].startswith('experimental/') is False, k[1], k[0]) for k in R}); T = {(h, s): [cell(g, h, s, w) for w in W] for _, _, h, g in hs for s in stds}
kind = lambda g, h: {'top': 'directly in the include directory', 'internal': 'internal (bits/, pstl/, detail/, *.tcc)'}.get(g) or ('`experimental/`' if h.startswith('experimental/') else 'other subdirectories')
n = collections.Counter((kind(g, h), s, answer(T[h, s])) for _, _, h, g in hs for s in stds)
print(f'{len(R)} runs. Actions: ' + ' and '.join(f'`{a}`' for a in acts) + '.\n\n| headers | dialect | answer | number |\n|---|---|---|---|')
for (k, s, a), c in sorted(n.items()): print(f'| {k} | {s} | {a} | {c} |')
diff = [h for _, _, h, _ in hs if len(stds) == 2 and T[h, stds[0]] != T[h, stds[1]]]
print(f'\nHeaders whose answers differ between {" and ".join(stds)}: {len(diff)}' + (': ' + ', '.join(f'`{h}`' for h in diff) if diff else '') + '.')
msg = lambda g, h, s, w: sum(len(R[g, h, s, w, a]['messages']) for a in acts if (g, h, s, w, a) in R and R[g, h, s, w, a]['rc'] == 0)
print(f'Messages on an accepted header (warnings), runs by compiler: ' + ', '.join(f'{NAME[w]} {sum(msg(g, h, s, w) > 0 for _, _, h, g in hs for s in stds)}' for w in W) + '.')
print('\n| header | ' + ' | '.join(f'{s}: {NAME[w]}' if w == 'k22' else NAME[w] for s in stds for w in W) + ' |\n|---|' + '---|' * (len(stds) * 5))
for _, _, h, g in hs: print(f'| `{h}` | ' + ' | '.join(c for s in stds for c in T[h, s]) + ' |')
