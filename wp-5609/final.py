import json,statistics as S
from collections import defaultdict
D=defaultdict(dict);L=defaultdict(dict)
for f in('early-b0','b1','early-b2','hdr','w3','w4','pch'):
    for l in open(f'data/{f}.jsonl'):
        r=json.loads(l); 
        if any(x['rc'] for x in r['runs']): continue
        D[r['id']][r['build']]=S.median(x['ins'] for x in r['runs'])
        if r.get('mem'): L[r['id']][r['build']]=r['mem']['total'][1]
R=defaultdict(dict)
import glob
for f in glob.glob('data/rss*.jsonl'):
    for l in open(f):
        r=json.loads(l); R[r['id']][r['build']]=S.median(x[0] for x in r['rss'])
def grp(u):
    b,_,lv=u.partition('@'); lv='@19' if lv else ''; p=b.split('/')
    if b in('w1/frontend/using-virtual-lattice','w1/frontend/member-call-chain'): return 'w1/frontend superlinear pair'+lv
    if p[0]=='w2': return '/'.join(p[:2]+p[-1:])+lv
    if p[0]=='w4': return 'w4/'+p[2]+lv
    if p[1]=='pch': return 'w1/pch/'+p[-1].split('-')[0]
    return '/'.join(p[:2])+lv
G=defaultdict(list)
for u in D:
    if all(b in D[u] for b in('B0','B1','B2')): G[grp(u)].append(u)
def ch(T,us):
    us=[u for u in us if all(b in T.get(u,{}) for b in('B0','B1','B2'))]
    if not us: return 'n/a'
    s=[sum(T[u][b] for u in us) for b in('B0','B1','B2')]
    return f"{100*(s[1]/s[0]-1):+.1f}% then {100*(s[2]/s[1]-1):+.1f}% (total {100*(s[2]/s[0]-1):+.1f}%)"
for g in sorted(G): print(g,f'n={len(G[g])}','| ins',ch(D,G[g]),'| rss',ch(R,G[g]),'| live',ch(L,G[g]))
