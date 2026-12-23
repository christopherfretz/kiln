import json,sys
# rows.py A B unit files...: memory rows by |delta live|
A,B,u=sys.argv[1:4]; d={}
for f in sys.argv[4:]:
    for l in open(f):
        r=json.loads(l)
        if r['id']==u: d[r['build']]=r['mem']
a,b=d[A],d[B]; z=[0,0,0]
R=sorted(set(a)|set(b),key=lambda k:-abs(b.get(k,z)[1]-a.get(k,z)[1]))
print(u,'total live',a['total'][1],'->',b['total'][1],'reserved',a['total'][2],'->',b['total'][2])
for k in R[:35]:
    x,y=a.get(k,z),b.get(k,z)
    if x!=y: print('  %-42s count %8d->%8d live %9d->%9d (%+d) resv %+d'%(k+('' if k in a else ' [new]'),x[0],y[0],x[1],y[1],y[1]-x[1],y[2]-x[2]))
