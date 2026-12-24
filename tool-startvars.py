"""startvars.py <set> [level]: variables and start-up functions defined by clang's -O0 module and not by kiln's, and the reverse"""
import sys,re
src=open('PROBES/count.py').read(); S=sys.argv[1]; LV=sys.argv[2] if len(sys.argv)>2 else '22'; sys.argv=['x','PROBES/sv-tmp',S]
exec(src[:src.index('T=collections.Counter()')])
K='PROBES/rel/kiln++'
VAR=re.compile(r'^@("[^"]*"|[\w.$]+) = (?!external|extern_weak|.*\balias )(.*)$')
def parse(it):
    V={}; F=set(); cur=None; refs=[]
    for l in it:
        if cur is not None:
            if l.startswith('}'): F.add((cur,' '.join(dict.fromkeys(refs)))); cur=None
            else: refs+= [x.strip('"') for x in re.findall(r'@("[^"]*"|[\w.$]+)',l)]
            continue
        if l.startswith('@'):
            m=VAR.match(l)
            if m:
                n=m[1].strip('"')
                if not n.startswith(('.str','llvm.','__const','.L','__PRETTY','switch.table','anon.','constinit','.constant','.compoundliteral','_ZTV','_ZTI','_ZTS','_ZTT','_ZTC')) and not re.match(r'__(PRETTY_)?(FUNCTION|func)__',n):
                    V[re.sub(r'\.\d+$','',n)]=' '.join(w for w in m[2].split()[:3] if w in('internal','linkonce_odr','weak_odr','private','common','dso_local','weak'))
        elif l.startswith('define') and re.search(r'@("?)(__cxx_global_var_init|_GLOBAL__|__cxx_global_array_dtor|__tls_init)',l):
            cur=re.sub(r'[.\d]+$','',re.search(r'@"?([\w.$]+)',l)[1]); refs=[]; 
            cur='init' if cur.startswith('__cxx_global_var_init') else cur
    return V,F
def ir(c,a):
    p=subprocess.Popen([*c,'-w',*[x for x in a if x not in('-c','-fsyntax-only','-fkiln-static-init-facts')],'-O0','-S','-emit-llvm','-o','-'],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,errors='replace',preexec_fn=pre)
    r=parse(p.stdout); return (None,None) if p.wait() else r
norm=lambda F:{x for n,x in F if n=='init'}
def one2(u):
    n,a=u; k=ir([K,'-fclang-compat='+LV],a); c=ir(['clang++-'+LV],a); return n,k,c
T=collections.Counter(); D=collections.defaultdict(list)
with cf.ThreadPoolExecutor(3) as ex:
    for n,(kv,kf),(cv,cf_) in ex.map(one2,U):
        if kv is None or cv is None: T[f'MISSING kiln={kv is None} clang={cv is None}']+=1; print(n,'MISSING',kv is None,cv is None,flush=True); continue
        T['units']+=1; T['variables kiln']+=len(kv); T['variables clang']+=len(cv); T['start functions kiln']+=sum(x[0]=='init' for x in kf); T['start functions clang']+=sum(x[0]=='init' for x in cf_)
        for w,s,vv in(('CLANG-ONLY var',set(cv)-set(kv),cv),('KILN-ONLY var',set(kv)-set(cv),kv)):
            for x in sorted(s): T[w]+=1; D[w+' '+vv[x]].append((n,x))
        for w,s in(('CLANG-ONLY start',norm(cf_)-norm(kf)),('KILN-ONLY start',norm(kf)-norm(cf_))):
            for x in sorted(s): T[w]+=1; D[w].append((n,x[:300]))
        print(n,len(kv),len(cv),flush=True)
print('---- totals'); [print(v,k,sep='\t') for k,v in T.items()]
for w,l in D.items():
    c=collections.Counter(x for _,x in l); print('==',w,len(l),'distinct',len(c)); [print('  ',v,k) for k,v in c.most_common(40)]
