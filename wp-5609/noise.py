import json,sys,statistics as S
f=sys.argv[1]; A,B=sys.argv[2:4]
d={}
for l in open(f):
    r=json.loads(l); d[r['id'],r['build']]=r
def med(r,k): return S.median(x[k] for x in r['runs'])
for k in('ins','rss','pf','ut'):
    within=[];ab=[]
    for (i,b),r in d.items():
        if b!=A or (i,B) not in d: continue
        v=[x[k] for x in r['runs']]
        if min(v)<=0: continue
        within.append(((max(v)-min(v))/S.median(v)*100,i))
        ab.append((abs(med(d[i,B],k)/med(r,k)-1)*100,i))
    within.sort();ab.sort()
    q=lambda x,p:x[min(len(x)-1,int(p*len(x)))]
    print(k,'n',len(ab),'spread(max-min)/med%% median %.3f p90 %.3f max %.3f %s'%(q(within,.5)[0],q(within,.9)[0],*within[-1]),'| A/A median-delta%% median %.3f p90 %.3f max %.3f %s'%(q(ab,.5)[0],q(ab,.9)[0],*ab[-1]))
bad=[(i,b,[x['rc'] for x in r['runs']],r['runs'][0]['err'][:200]) for (i,b),r in d.items() if any(x['rc'] for x in r['runs'])]
print('failures',bad)
md=[i for (i,b),r in d.items() if b==A and (i,B) in d and (r.get('mem')!=d[i,B].get('mem') or r.get('oven')!=d[i,B].get('oven'))]
print('mem/oven rows differing A/A',len(md),md[:5])
