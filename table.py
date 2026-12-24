#!/usr/bin/env python3
"""table.py RESULTS.jsonl [prefix] [-v]: per cell the answer of each compiler: I instantiated, n not, ? witnesses disagree or a failure; c! control failed."""
import sys, json, collections, gen
CS = ['k22', 'c22', 'k19', 'c19', 'g13', 'g14', 'g16']
R = collections.defaultdict(dict)
for l in open(sys.argv[1]):
    j = json.loads(l); R[j['id']][j['cc']] = j
def ans(j):
    r, w = j['r'], j['want']; out = set(); note = ''
    for k in ('f0', 'f2'):
        if k in r:
            v = r[k]
            if not isinstance(v, int): out.add('E' if v == 'E' else 'T'); continue
            who, h = divmod(v, 60)
            if h not in (7, 50): out.add('X%s' % v); continue
            out.add('I' if h == 50 else 'n')
            if who != w: note += f'who{who}'
    if j['id'].split('|')[1] == 'deleted_direct' and r.get('h') == 'E' and 'delete' in j['err'].get('h', ''): r['h'] = 'N'
    if 'h' in r: out.add({'I': 'I', 'N': 'n'}.get(r['h'], r['h']))
    a = out.pop() if len(out) == 1 else '?' + ','.join(f'{k}={v}' for k, v in r.items() if k in ('f0', 'f2', 'h'))
    if 'cf' in r and not (isinstance(r['cf'], int) and r['cf'] % 60 == 50): note += f'c!{r["cf"]}'
    if 'ch' in r and r['ch'] != 'I': note += f'h!{r["ch"]}'
    return a, note
if __name__ == '__main__':
    pre = sys.argv[2] if len(sys.argv) > 2 else ''
    for i, d in R.items():
        if not i.startswith(pre): continue
        a = {c: ans(d[c]) for c in d}
        t = ' '.join(f'{c}={"".join(a[c]) }' if a[c][1] else f'{c}={a[c][0]}' for c in CS if c in a)
        print(f'{i:52} {t}')
        if '-v' in sys.argv:
            for c in d:
                if d[c]['err']: print('     ', c, d[c]['err'])
