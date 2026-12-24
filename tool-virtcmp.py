"""virtcmp.py <set> <level>: non-pure virtual member functions, clang's AST (22 library) against kiln's record"""
import sys,re
S,L=sys.argv[1:3]; src=open('PROBES/count.py').read(); sys.argv=['x','PROBES/u-again',S]
exec(src[:src.index('T=collections.Counter()')])
P='PROBES/'
def f(u):
    a=[x for x in u[1] if x not in('-c','-fsyntax-only') and not x.startswith('-fkiln')]
    try:
        c=subprocess.run([P+'virt','-w',*a],capture_output=True,text=True,timeout=900,preexec_fn=pre)
        k=subprocess.run([P+'emit_virt','-w','-fsyntax-only',f'-fclang-compat={L}',*a],capture_output=True,text=True,timeout=900,preexec_fn=pre)
    except Exception as e: return u[0],None,None,str(e)
    return u[0],c,k,''
C=collections.Counter(); E=collections.defaultdict(collections.Counter)
with cf.ThreadPoolExecutor(2) as ex:
    for n,c,k,e in ex.map(f,U):
        if c is None or c.returncode or k.returncode or 'errors\t0' not in k.stdout: C['MISSING']+=1; print(n,'MISSING',e,(c.stderr[:150],k.stderr[:150]) if c else ''); continue
        C['units']+=1; cl={x[1]:x for x in (l.split('\t') for l in c.stdout.splitlines()) if len(x)>2}; kl={x[1]:x for x in (l.split('\t') for l in k.stdout.splitlines()) if len(x)>2}
        for s,x in cl.items():
            if x[0]=='pure': C['clang pure']+=1; continue
            C['clang non-pure virtual']+=1; y=kl.get(s); how='no such function in kiln' if y is None else y[2]
            w=f"{how} | clang: {x[2]}"; C[w]+=1
            if not how.startswith('recorded'): E[w][s+' '+re.sub(r'.*/','',x[3])]+=1
        for s in set(kl)-set(cl): C['kiln only: '+kl[s][0]+' '+kl[s][2]]+=1; E['kiln only: '+kl[s][0]+' '+kl[s][2]][s]+=1
for k,v in C.most_common(): print(v,len(E[k]) or '',k,[a for a,_ in E[k].most_common(5)],sep='\t')
