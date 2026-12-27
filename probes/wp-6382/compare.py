#!/usr/bin/env python3
"""compare.py <clang.json> <old.json> <new.json>: every program where the new compiler is worse than the old one, with clang as the measure."""
import collections, json, sys
c, a, b = (json.load(open(f)) for f in sys.argv[1:4])
if not c.keys() == a.keys() == b.keys(): sys.exit('the three results are not of the same programs')
rank = {'right': 0, 'refused': 1, 'crash': 2, 'wrong': 3}
def cl(v, w): return 'right' if v == w else 'wrong' if v[0].isdigit() else 'crash' if v.startswith('CRASH') else 'refused'
gone = [k for k in c if 'MISSING' in (c[k], a[k], b[k])]; rest = [k for k in c if k not in gone]
use = [k for k in rest if c[k][0].isdigit()]; n = collections.Counter((cl(a[k], c[k]), cl(b[k], c[k])) for k in use)
print(len(c), 'programs;', len(gone), 'without an answer', gone); print('clang refuses', len(rest) - len(use), '; old and new differ there on', [k for k in rest if k not in use and a[k] != b[k]])
for (x, y), m in sorted(n.items()): print(f'{x} -> {y}: {m}')
worse = [k for k in use if rank[cl(b[k], c[k])] > rank[cl(a[k], c[k])]]
print('worse', len(worse)); [print(' ', k, '| clang', c[k], '| old', a[k], '| new', b[k]) for k in worse]
