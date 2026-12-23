# compact table: one line per form x (ref/obj) x (poly/mono), kinds sharing a result grouped
import json,sys
d=json.load(open('m/res.json')); cols=sys.argv[1:]
rows={}
for n in d:
    if not n.endswith('-run'): continue
    k,r,p,f,_=n.split('-'); a=d[n]; b=d[n[:-3]+'bad']
    def c(x):
        if x not in a: return '-'
        s=a[x].split(':')[0]; t=b[x]
        inst={'yes':'Y','no':'n'}.get(t,'?')
        return f'{inst}/{s}'
    rows.setdefault((f,r,p,tuple(c(x) for x in cols)),[]).append(k)
last=None
for (f,r,p,c),ks in rows.items(): print(f'{f:22} {r} {p}  '+'  '.join(f'{x:8}' for x in c)+'  '+','.join(ks))
