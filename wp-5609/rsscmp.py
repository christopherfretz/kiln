import json,sys,statistics as S,math
from collections import defaultdict
A,B,f=sys.argv[1:4]; d={}
for l in open(f):
    r=json.loads(l); d[r['id'],r['build']]=[S.median(x[k] for x in r['rss'])/1024 for k in range(4)]
c=defaultdict(list)
for (i,b),r in sorted(d.items()):
    if b==A and (i,B) in d:
        p=i.split('/'); c['/'.join(p[:2])+('/'+p[-1] if p[0]=='w2' else '')].append((i,r,d[i,B]))
for k,L in c.items():
    g=lambda j:(sum(a[j] for _,a,_ in L),sum(b[j] for _,_,b in L))
    print(f"## {k} n={len(L)} "+' '.join('%s %.1f->%.1fMB (%+.1f, %+.1f%%)'%(n,*g(j),g(j)[1]-g(j)[0],(g(j)[1]/g(j)[0]-1)*100) for j,n in((0,'maxrss'),(2,'anon'),(3,'file'))),'gmean maxrss %+.1f%%'%((math.exp(sum(math.log(b[0]/a[0]) for _,a,b in L)/len(L))-1)*100))
    if len(sys.argv)>4:
        for i,a,b in sorted(L,key=lambda t:-(t[2][2]-t[1][2])): print('   %-38s maxrss %6.1f->%6.1f  anon %6.1f->%6.1f (%+.1f)  file %5.1f->%5.1f (%+.1f)'%(i,a[0],b[0],a[2],b[2],b[2]-a[2],a[3],b[3],b[3]-a[3]))
