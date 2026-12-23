import json,sys,math
from collections import defaultdict
fs=['data/x2.jsonl','data/early-b2.jsonl','data/early-b0.jsonl','data/w4.jsonl','data/hdr.jsonl','data/w3.jsonl']
D=defaultdict(dict); L=defaultdict(dict)
def key(r): return r['id']
for f in fs:
    for l in open(f):
        r=json.loads(l)
        i=[x['ins'] for x in r['runs']]
        if isinstance(i,list): i=sorted(i)[len(i)//2]
        D[r['build']][key(r)]=i
        if 'mem' in r: L[r['build']][key(r)]=sum(v for c,v,_ in r['mem'].values())
def grp(u):
    if u in('w1/frontend/using-virtual-lattice','w1/frontend/member-call-chain'): return 'superlinear'
    if u.startswith('w4'): return '/'.join(u.split('/')[:3])
    p=u.split('/'); lv='@19' if u.endswith('@19') else ''
    return '/'.join(p[:2])+('/'+p[-1] if p[0]=='w2' and not lv else '')+lv
gs=sorted({grp(u) for u in D['XC'] if not u.endswith('@19')})
want=sys.argv[1:] or [b for b in D if b.startswith('X') and b!='XC']
print('control vs B2:', {g:round(100*(sum(D['XC'][u] for u in D['XC'] if grp(u)==g)/sum(D['B2'][u] for u in D['XC'] if grp(u)==g)-1),2) for g in gs})
for b in want:
    out=[]
    for g in gs:
        U=[u for u in D[b] if grp(u)==g and u in D['XC']]
        if not U: continue
        c=sum(D['XC'][u] for u in U); x=sum(D[b][u] for u in U); b0=sum(D['B0'][u] for u in U if u in D['B0']); cc=sum(D['XC'][u] for u in U if u in D['B0'])
        gr=cc-b0
        out.append(f"{g} {100*(x/c-1):+.2f}% ({100*(c-x)/gr:.0f}% of growth)" if gr>0 else f"{g} {100*(x/c-1):+.2f}%")
    print(b,'; '.join(out))
