import sys
P='$B/wp-5610-probes/'; labs=sys.argv[2].split(','); std=sys.argv[1]
T=[dict(l.split() for l in open(f'{P}out/{l}.{std}.txt')) for l in labs]
rows=[l.split()[1] for l in open(P+'rows.txt')]
RES={'ne':1,'lt':1,'le':1,'gt':0,'ge':0}
G={}; order=[]
def cell(x,op):
    if not x.isdigit(): return x
    x=int(x); assert x%2==RES[op],(op,x); return ('%d'%(x>>2))+('r' if x&2 else '')
for n in rows:
    p=n.split('_')
    op=p[1] if p[0] in('ct','lc','lct') else p[0]
    k='_'.join(q for i,q in enumerate(p) if not (q==op and i==(1 if p[0] in('ct','lc','lct') else 0)))
    v=tuple(cell(t[n],op) for t in T)
    if k not in G: G[k]={}; order.append(k)
    G[k].setdefault(v,[]).append(op)
print(f'{"row":22}'+' '.join(f'{l:>7}' for l in labs)+'  ops')
for k in order:
    for v,o in G[k].items(): print(f'{k:22}'+' '.join(f'{x:>7}' for x in v)+'  '+('all 5' if len(o)==5 else ' '.join(o)))
