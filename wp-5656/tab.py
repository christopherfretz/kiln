import json,sys
d=json.load(open(sys.argv[1])); a=sys.argv[2]; b=sys.argv[3] if len(sys.argv)>3 else 'c22'
print('compare',a,'vs',b)
n=0; rows={}
for name in d:
    if not name.endswith('-run'): continue
    base=name[:-4]; r=d[name]; q=d[base+'-bad']
    x=(r[a],q[a]); y=(r[b],q[b])
    if x!=y: rows.setdefault((base.split('-')[3],x,y),[]).append('-'.join(base.split('-')[:3])); n+=1
for (f,x,y),v in sorted(rows.items()): print(f'{f:22} {a}={x[0]}/{x[1]} {b}={y[0]}/{y[1]}  ', ' '.join(v))
print(n,'rows differ of',len(d)//2)
