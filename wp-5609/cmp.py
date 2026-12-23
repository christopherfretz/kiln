import json,sys,statistics as S,math
from collections import defaultdict
# cmp.py A B files... : per-unit ins/rss/accounted + aggregates per class + memory rows
A,B=sys.argv[1:3]; d={}
for f in sys.argv[3:]:
    for l in open(f):
        r=json.loads(l); d[r['id'],r['build']]=r
med=lambda r,k:S.median(x[k] for x in r['runs'])
cls=defaultdict(list)
for (i,b),r in sorted(d.items()):
    if b!=A or (i,B) not in d: continue
    s=d[i,B]
    if any(x['rc'] for x in r['runs']+s['runs']): print('FAIL',i,[x['rc'] for x in r['runs']],[x['rc'] for x in s['runs']],(r['runs'][0]['err'] or s['runs'][0]['err'])[-200:]); continue
    o=dict(id=i,ins=(med(r,'ins'),med(s,'ins')),rss=(med(r,'rss'),med(s,'rss')))
    for k,ix in(('live',1),('resv',2)):
        if r.get('mem') and s.get('mem'): o[k]=(r['mem']['total'][ix],s['mem']['total'][ix])
    ov=(r.get('oven'),s.get('oven')); o['ov']=''
    if ov[0] and ov[1]:
        o['ov']=' '.join(f"{k}:{ov[0].get(k)}->{ov[1].get(k)}" for k in('steps','bytes','peak_bytes','peak_arena','calls','evaluations','static_bytes','frozen_bytes') if ov[0].get(k)!=ov[1].get(k))
    p=i.split('@')[0].split('/'); lv='@'+i.split('@')[1] if '@' in i else ''
    c='/'.join(p[:2])+('/'+p[-1] if p[0]=='w2' else '/'+p[2] if p[0]=='w4' else '/'+p[-1].split('-',1)[0]+('/'+p[-1].split('-')[1] if '-' in p[-1] else '') if p[1]=='pch' else '')+lv
    cls[c].append(o)
f=lambda t:'%+.1f%%'%((t[1]/t[0]-1)*100)
for c,L in cls.items():
    print(f'## {c} n={len(L)}',end='')
    for k in('ins','rss','live','resv'):
        V=[o[k] for o in L if k in o]
        if V: print(f"  {k}: sum {f((sum(a for a,_ in V),sum(b for _,b in V)))} gmean {(math.exp(sum(math.log(b/a) for a,b in V)/len(V))-1)*100:+.1f}%",end='')
    print()
    if '-v' in sys.argv or True:
        for o in sorted(L,key=lambda o:-o['ins'][1]/o['ins'][0]):
            print('  %-42s ins %8.0fM->%8.0fM %7s | rss %6.1f->%6.1fMB %7s'%(o['id'],o['ins'][0]/1e6,o['ins'][1]/1e6,f(o['ins']),o['rss'][0]/1024,o['rss'][1]/1024,f(o['rss'])),end='')
            if 'live' in o: print(' | live %6.2f->%6.2fMB %7s resv %7s'%(o['live'][0]/1e6,o['live'][1]/1e6,f(o['live']),f(o['resv'])),o['ov'],end='')
            print()
