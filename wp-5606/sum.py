import re,glob,sys,collections
P='$B/wp-5606-probes/'
c20=set(open(P+'units/count20.txt').read().split())
groups={}
for f in sorted(glob.glob(P+'count2/*.log')):
    n=f.split('/')[-1][:-4]; b,lv=n.rsplit('@',1)
    if b.startswith('sup-'):
        gs=['support-137']+(['support-20'] if b[4:] in c20 else [])
    else: gs=[b]
    for g in gs: groups.setdefault((g,lv),[]).append(n)
def tot(d,n):
    r=collections.Counter(); m=0
    for l in open(P+d+'/'+n+'.log',errors='replace'):
        if l.startswith('WP5606-TOTAL'):
            _,k,rest=l.split(' ',2); r[rest.strip()]+=int(k)
        elif l.startswith('WP5606-MOVED'): m+=1
    return r,m
def consts(d,n):
    v={}
    for l in open(P+d+'/'+n+'.log',errors='replace'):
        if l.startswith(('WP5606-CONSTS','WP5606-STATES')):
            for k,x in re.findall(r'([\w-]+)=(\d+)',l): v[k]=int(x)
    return v
pert=0
for (g,lv),ns in sorted(groups.items()):
    T=collections.Counter();M=0;ce=0;ee=0;a=collections.Counter();b=collections.Counter()
    for n in ns:
        t,m=tot('count2',n);T+=t;M+=m
        te,_=tot('count2e',n)
        x=sum(v for k,v in t.items() if k.endswith('end=C')); y=sum(v for k,v in te.items() if k.endswith('end=C'))
        if x!=y: pert+=1; print('PERTURBED',n,x,y)
        a.update(consts('count2e',n)); b.update(consts('count2fix',n))
    f=lambda k:'%d/%d'%(T[k+' decl=C end=C'],T[k+' decl=N end=N'])
    print(f"{g}@{lv} units={len(ns)} MOVED={M} int C/N={f('int')} ref={f('ref')} constagg={f('constagg')} agg={f('agg')} nohook={T['nohook decl=? end=C']+T['nohook decl=? end=N']} dep={T['nohook-dependent decl=? end=N']} | consts {a['values']}->{b['values']} bytes {a['content_bytes']}->{b['content_bytes']} | states NE {a['not-evaluated']}->{b['not-evaluated']} NC {a['not-constant']}->{b['not-constant']} V {a['value']}->{b['value']}")
print('units whose end totals differ between counting on and off:',pert)
