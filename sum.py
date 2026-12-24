#!/usr/bin/env python3
"""sum.py RESULTS [prefix]: patterns -> cells, disagreements and failed controls apart."""
import sys, json, collections
import table as t
P = collections.defaultdict(list); odd = []
pre = sys.argv[2] if len(sys.argv) > 2 else ''
R = collections.defaultdict(dict)
for l in open(sys.argv[1]):
    j = json.loads(l); R[j['id']][j['cc']] = j
part = 0
for i, d in R.items():
    if not i.startswith(pre): continue
    if len(d) < 7: part += 1; continue
    a = {c: t.ans(d[c]) for c in t.CS}
    P[' '.join(f'{c}={a[c][0]}' for c in t.CS)].append(i)
    if any(a[c][1] or a[c][0][0] not in 'In' for c in t.CS): odd.append((i, a, d))
print('cells', sum(map(len, P.values())), 'incomplete', part)
for p, ids in sorted(P.items(), key=lambda x: -len(x[1])):
    print(f'\n[{len(ids)}] {p}')
    g = collections.defaultdict(lambda: collections.defaultdict(list))
    for i in ids:
        r, c, f = i.split('|'); g[r][c].append(f[:3])
    for r, cs in g.items(): print('   ', r + ':', ' '.join(f'{c}({",".join(f)})' for c, f in cs.items()))
print('\nODD (a witness disagrees, a wrong function ran, or a control does not instantiate):', len(odd))
for i, a, d in odd: print(i, ' '.join(f'{c}={a[c][0]}{a[c][1]}' for c in t.CS if a[c][1] or a[c][0][0] not in 'In'), '|', next((v for c in t.CS for v in d[c]['err'].values()), '').split('error:')[-1][:150])
