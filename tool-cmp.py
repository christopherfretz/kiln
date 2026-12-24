"""cmp.py LIST OUT [flags]: rows of emit_rows against the -O0 module of kiln++ of the same commit. LIST: name<TAB>args"""
import re,sys,os,subprocess,shlex,concurrent.futures as cf,resource,signal,collections
L,O=sys.argv[1:3]; X=sys.argv[3:]
D='PROBES'
def run(b,a,t=300):
    e={k:v for k,v in os.environ.items() if not k.startswith('KILN')}
    def pre(): os.nice(15); resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.setsid()
    p=subprocess.Popen([b]+a,env=e,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,preexec_fn=pre)
    try: o,_=p.communicate(timeout=t); return p.returncode,o.decode('utf8','replace')
    except subprocess.TimeoutExpired: os.killpg(p.pid,signal.SIGKILL); p.communicate(); return 'TIMEOUT',''
LK='private|internal|available_externally|linkonce_odr|linkonce|weak_odr|weak|common|appending|extern_weak|external'
nm=r'@(?:"((?:[^"\\]|\\.)*)"|([\w.$-]+))'
unq=lambda s: re.sub(r'\\([0-9A-Fa-f]{2})',lambda m: chr(int(m[1],16)),s)
G=re.compile(rf'^{nm} = (?:({LK}) )?(.*)$'); F=re.compile(rf'^(define|declare) (?:({LK}) )?(.*?){nm}\((.*)$')
REF=re.compile(nm)
def module(t):
    m={}; used=set(); cused=set(); cd={'ctor':[],'dtor':[]}
    for l in t.splitlines():
        if l[:1]=='@':
            g=G.match(l)
            if not g: continue
            n=unq(g[1] if g[1] is not None else g[2]); lk=g[3] or ''; r=g[4]
            if n in('llvm.used','llvm.compiler.used'):
                (used if n=='llvm.used' else cused).update(unq(a or b) for a,b in REF.findall(r)); continue
            if n in('llvm.global_ctors','llvm.global_dtors'):
                cd.setdefault('key',set()).update(unq(a or b) for a,b in re.findall(r'\}, \{|ptr '+nm+r' \}',r) if a or b); cd['ctor' if 'ctors' in n else 'dtor']+=[(int(p),unq(a or b)) for p,a,b in re.findall(r'i32 (\d+), ptr '+nm,r)]; continue
            k='alias' if re.search(r'\balias\b|\bifunc\b',r.split('@')[0]) else 'var'
            defd=not(lk in('external','extern_weak'))
            if lk=='available_externally': defd=False
        elif l[:7] in('define ','declare'):
            g=F.match(l)
            if not g: continue
            n=unq(g[4] if g[4] is not None else g[5]); lk=g[2] or ''; r=g[3]+' ~~ '+g[6]; k='fn'; defd=l[1]=='e' and l[2]=='f' and lk!='available_externally'
        else: continue
        sec=re.search(r' section "((?:[^"\\]|\\.)*)"',r)
        pre=r.split('~~')[0] if k=='fn' else r[:60]
        tls=re.search(r'thread_local(?:\((\w+)\))?',pre)
        m[n.lstrip('\x01')]=dict(k=k,lk=lk or 'external',d=defd,vis='Hidden' if re.search(r'\bhidden\b',pre) else 'Protected' if re.search(r'\bprotected\b',pre) else 'Default',sec=sec and unq(sec[1]),tls=tls and {None:'1','localdynamic':'2','initialexec':'3','localexec':'4'}[tls[1]])
    return m,used,cused,cd
def want(e,f,kind):
    if e.startswith('OnUse(Internal'): return 'internal'
    if e in('OnUse(ModuleImplementation)','Always(Strong)'): return 'external'
    if e.startswith('OnUse'): return 'weak' if kind!='vt' and 'weak' in f else 'linkonce_odr'
    if e=='Always(WeakOdr)': return 'weak_odr'
    if e=='Always(Weak)': return 'weak'
    if e=='Always(Retained)' and kind!='fn': return 'internal' if 'internal' in f else 'weak' if 'weak' in f else 'linkonce_odr'
GEN=re.compile(r'^(_ZTS|_ZTI|_ZTT|_ZGV|_ZTW|_ZTH|_ZGR|_ZThn?|_ZTv|_ZTc|_ZTC|_ZZ|_ZGIW|_ZGTt|_ZTAX|__cxx_global_|_GLOBAL__|_ZN\d*_?GLOBAL__sub|\.str|\.L|str|llvm\.|__clang_call_terminate|__const\.|__tls_|__dso_handle|__cfi|__kiln|\.|constinit|_ZTVN10__cxxabiv)')
def one(l):
    n,a=l; a=[x for x in shlex.split(a) if x not in('-fsyntax-only','-c')]+X; c=collections.Counter(); bad=[]
    r1,rows=run(D+'/emit_rows',['-w','-fsyntax-only','-fkiln-static-init-facts']+a)
    if r1!=0 or not rows.startswith('errors\t0'): return n,'no-tree',c,bad
    r2,ir=run(D+'/rel/kiln++',['-w']+a+['-S','-emit-llvm','-o','-'])
    if r2!=0: return n,f'no-module rc={r2}',c,bad
    m,used,cused,cd=module(ir); seen={}; 
    for l in rows.splitlines():
        x=l.split('\t')
        if x[0]=='invalid': c['invalid '+x[1]]+=1; continue
        if x[0]!='row' or x[1]=='asm': c['asm']+=x[0]=='row'; continue
        _,kind,names,e,base,f=x; f=f.split()
        c[f'entries {kind}']+=1
        if names=='-': continue
        for s in names.split(' '): seen.setdefault(s.lstrip('\x01'),[]).append((kind,e,base,f,names))
    byent={}
    for s,v in seen.items():
        es={(k,e) for k,e,*_ in v}
        if len(v)>1: c['shared names']+=1
        o=m.get(s)
        for kind,e,base,f,names in v:
            if o is None: 
                if e.startswith('OnUse'): c[f'{kind} OnUse absent, {"" if "unit-used" in f else "not "}marked used']+=1
                continue
            if not o['d']:
                c['undefined reference']+=1
                if not e.startswith('Elsewhere') and len(v)==1 and o['lk']!='available_externally': bad.append(f'UNDEFINED-BUT\t{e}\t{kind}\t{s}')
                continue
            c['defined']+=1
            if e.startswith('OnUse'): c[f'{kind} OnUse defined, {"" if "unit-used" in f else "not "}marked used']+=1
            if e.startswith(('Elsewhere','NoSymbol')):
                if len(v)==1: bad.append(f'DEFINED-BUT\t{e}\t{kind}\t{s}\t{o["lk"]}')
                continue
            if e.startswith('Unknown'): c['defined, cannot tell']+=1; bad.append(f'DEFINED-CANNOT-TELL\t{e}\t{kind}\t{s}'); continue
            if len(v)>1: continue
            w=want(base if e=='Always(Retained)' and kind=='fn' else e,f,kind)
            if w is None: c['linkage not judged']+=1
            else:
                c['linkage compared']+=1
                if w!=o['lk']: bad.append(f'LINKAGE\t{e}/{base}\t{kind}\t{s}\twant {w}\tgot {o["lk"]}')
            g=lambda k: next((z[len(k)+1:] for z in f if z.startswith(k+'=')),None)
            if o['lk'] not in('internal','private'):
                c['visibility compared']+=1
                if g('vis')!=o['vis']: bad.append(f'VISIBILITY\t{e}\t{kind}\t{s}\t{g("vis")}\t{o["vis"]}')
            if kind=='vt': continue
            if 'pragma-section' not in f and o['k']!='alias':
                c['section present']+=bool(o['sec'] or g('section'))
                if (g('section') or None)!=(o['sec'] or None): bad.append(f'SECTION\t{e}\t{kind}\t{s}\t{g("section")}\t{o["sec"]}')
            u=s in used; cu=s in cused
            if u and 'used' not in f and 'retain' not in f and s in cd.get('key',()): c['in llvm.used only as key of its own initializer']+=1; continue
            c['used/retain present']+=('used' in f or 'retain' in f)
            if ('used' in f)!=(u or cu) and not('retain' in f and u): bad.append(f'USED\t{e}\t{kind}\t{s}\t{"used" in f}\tllvm.used={u} compiler.used={cu}')
            if ('retain' in f)!=u: bad.append(f'RETAIN\t{e}\t{kind}\t{s}\t{"retain" in f}\t{u}')
            for z in('ctor','dtor'):
                p=g(z); q=[b for b,t in cd[z] if t==s]; c[z+' present']+=bool(p or q)
                if [int(p)] != q if p is not None else bool(q): bad.append(f'{z.upper()}\t{e}\t{kind}\t{s}\t{p}\t{q}')
            if kind=='var' or o['tls']:
                c['tls present']+=bool(o['tls'])
                if g('tls')!=o['tls']: bad.append(f'TLS\t{e}\t{kind}\t{s}\t{g("tls")}\t{o["tls"]}')
    for v in {(x[4],x[1],x[0]) for q in seen.values() for x in q if x[1].startswith('Always')}:
        c['always here']+=1
        if not any(m.get(s.lstrip('\x01'),{'d':0})['d'] for s in v[0].split(' ')): bad.append(f'ALWAYS-ABSENT\t{v[1]}\t{v[2]}\t{v[0]}')
    for s,o in m.items():
        if o['d'] and s not in seen:
            t=re.sub(r'\.\d+$','',s)
            if t in seen: c['defined under a numbered name']+=1
            elif GEN.match(s): c['compiler-made: '+GEN.match(s)[1]]+=1
            else: bad.append(f'NO-ENTRY\t{o["k"]}\t{o["lk"]}\t{s}')
    return n,'ok',c,bad
rows=[l.rstrip('\n').split('\t')[:2] for l in open(L)]; T=collections.Counter(); S=collections.Counter(); B=collections.Counter()
with cf.ThreadPoolExecutor(2) as ex, open(O,'w') as f:
    for n,s,c,b in ex.map(one,rows):
        S[s]+=1; T.update(c)
        if s.startswith('no-module') and 'rc=1' not in s: f.write(f'{n}\t{s}\n')
        for z in b: B[' '.join(z.split('\t')[:3])]+=1; f.write(n+'\t'+z+'\n')
        f.flush()
print(dict(S)); [print(v,k,sep='\t') for k,v in sorted(T.items())]; print('---- mismatches'); [print(v,k,sep='\t') for k,v in B.most_common()]
