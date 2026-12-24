"""split.py <set> <level>: the entries that only derived uses make, by odr-use kinds"""
import sys,re
S,L=sys.argv[1:3]; src=open('PROBES/count.py').read(); sys.argv=['x','PROBES/u-again',S]
exec(src[:src.index('T=collections.Counter()')])
def f(u):
    try: r=subprocess.run(['PROBES/emit_undef.new','-w','-fsyntax-only',f'-fclang-compat={L}',*u[1]],capture_output=True,text=True,timeout=900,preexec_fn=pre)
    except Exception as e: return u[0],None
    return u[0],r
C=collections.Counter(); E=collections.defaultdict(set); D=0; per=[]
with cf.ThreadPoolExecutor(2) as ex:
    for n,r in ex.map(f,U):
        if r is None or r.returncode: print(n,'MISSING',r and r.stderr[:200]); continue
        un=[l.split('\t') for l in r.stdout.splitlines() if l.startswith('undef\t')]; a=b=0
        for x in un:
            if x[2].split()[-1]=='use': a+=1; C['direct: '+x[5]]+=1; continue
            b+=1; k=f'derived: {x[1]} {x[2]} | {x[5]}'; C[k]+=1; E[k].add(x[4].split(' ')[0])
        per.append((n,a,b,sum('Virtual' in x[5] for x in un if x[2].split()[-1]!='use')))
for k,v in C.most_common(): print(v,len(E[k]) or '',k,sorted(E[k])[:4],sep='\t')
print('units',len(per),'direct',sum(p[1] for p in per),'derived',sum(p[2] for p in per),'with Virtual',sum(p[3] for p in per))
for i in(1,2,3):
    v=sorted(p[i] for p in per); print(['','direct','derived','virtual'][i],'median',v[len(v)//2],'max',v[-1])
