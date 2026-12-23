import sys,collections,re
# incdiff.py name totA(M) totB(M) topN: inclusive M-instr per function, B0 vs B2 (sample shares scaled to the measured totals)
n,TA,TB,top=sys.argv[1],float(sys.argv[2]),float(sys.argv[3]),int(sys.argv[4])
A,B=(sys.argv[5:7]+['b0','b2'])[:2] if len(sys.argv)>6 else ('b0','b2')
def key(y):
    f,_,loc=y.partition('@'); f=re.sub(r'(::h[0-9a-f]{16})?( ?\(?\.llvm\.\d+\)?)?$','',f); f=re.sub(r'\$.*?\$','',f) if f.startswith('_$') else f
    p=[x for x in f.split('::') if x and '$' not in x and not x.startswith('_<')]
    if '<impl' in f or 'impl$' in f: pass
    fn=p[-1] if p else f; m=re.match(r'(kiln_\w+)/src/(.*?)\.rs',loc)
    return (m[1][5:]+'/' if m else '')+fn
def rd(f):
    c=collections.Counter(); t=0
    for l in open(f):
        t+=1
        for k in {key(y) for y in l.rstrip('\n').split(';')}: c[k]+=1
    return c,t
a,ta=rd(f'$B/wp-5609-probes/stk/{A}-{n}.stk'); b,tb=rd(f'$B/wp-5609-probes/stk/{B}-{n}.stk')
for k in a: a[k]*=TA/ta
for k in b: b[k]*=TB/tb
print(n,TA,TB,'delta',TB-TA)
ks=[k for k in set(a)|set(b) if '/' in k]
import os
pat=os.environ.get('PAT')
if pat: ks=[k for k in ks if re.search(pat,k)]
for k in sorted(ks,key=lambda k:a[k]-b[k])[:top]:
    print('%7.0f ->%7.0f %+6.0f (%5.1f%%) %s'%(a[k],b[k],(b[k]-a[k]),100*(b[k]-a[k])/(TB-TA),('NEW ' if a[k]==0 else '')+k[:80]))
