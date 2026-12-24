"""attr.py [filter]: one program per attribute x position; object symbol facts of kiln (22, 19), clang 22, 19, g++ 14, 16; IR head line of kiln/clang"""
import subprocess,re,sys,os,resource,concurrent.futures as cf
D='PROBES/attr'; K='WORK/main-391fc8439/kiln++'
C={'kiln22':[K],'clang22':['clang++-22'],'kiln19':[K,'-fclang-compat=19'],'clang19':['clang++-19'],'g++14':['g++'],'g++16':['WORK/usr/local/bin/g++']}
env=dict(os.environ,LD_LIBRARY_PATH='WORK/usr/local/lib64')
def ga(x): return f'__attribute__(({x}))'
P={}
def add(attr,shape,pos,src): P[f'{attr}.{shape}.{pos}']=src+'\n'
USEF='int use(){ return fnq(1); }'; 
def fn(attr,A,pre='',ret='int',par='int',body='{ return 1; }',shape='fn',suffix=False,use=True,poss=None):
    b=A if not suffix else ''; e=' '+A if suffix else ''
    d=lambda on,df=False: f"{b+' ' if on and b else ''}{pre}{ret} fnq({par}){e if on else ''}"+(' '+body if df else ';')
    call='fnq(1)' if par else 'fnq()'
    u=f'void use(){{ (void){call}; }}' if use else ''
    seq={'first':[d(1),d(0),d(0,1),u],'middle':[d(0),d(1),d(0,1),u],'def':[d(0),d(0),d(1,1) if not suffix else None,u],'after-def':[d(0),d(0,1),d(1),u],
         'block-before':[f'void blk() {{ {d(1)} }}',d(0,1),u],'block-between':[d(0),f'void blk() {{ {d(1)} }}',d(0,1),u],'block-after':[d(0,1),f'void blk() {{ {d(1)} }}',u],
         'friend':[f'struct Q {{ friend {d(1)} }};',d(0,1),u],'friend-between':[d(0),f'struct Q {{ friend {d(1)} }};',d(0,1),u]}
    for p,l in seq.items():
        if poss and p not in poss: continue
        if None in l: continue
        if 'static ' in pre and ('block' in p or 'friend' in p): continue
        add(attr,shape,p,'\n'.join(x for x in l if x))
def ftm(attr,A,inl=''):
    T='template<class T> '; b='{ return 1; }'
    add(attr,'fn-template','primary-first',f'{T}{A} {inl}int fnq(T);\n{T}{inl}int fnq(T) {b}\ntemplate int fnq<int>(int);')
    add(attr,'fn-template','primary-def',f'{T}{inl}int fnq(T);\n{T}{A} {inl}int fnq(T) {b}\ntemplate int fnq<int>(int);')
    add(attr,'fn-template','primary-after-def',f'{T}{inl}int fnq(T) {b}\n{T}{A} {inl}int fnq(T);\ntemplate int fnq<int>(int);')
    add(attr,'fn-template','primary-implicit-inst',f'{T}{A} {inl}int fnq(T);\n{T}{inl}int fnq(T) {b}\nint use() {{ return fnq(1); }}')
    add(attr,'fn-template','primary-to-explicit-spec',f'{T}{A} {inl}int fnq(T) {b}\ntemplate<> {inl}int fnq<int>(int) {{ return 2; }}\nint use() {{ return fnq(1); }}')
    add(attr,'fn-template','spec-first',f'{T}{inl}int fnq(T) {b}\ntemplate<> {A} {inl}int fnq<int>(int);\ntemplate<> {inl}int fnq<int>(int) {{ return 2; }}\nint use() {{ return fnq(1); }}')
    add(attr,'fn-template','spec-def',f'{T}{inl}int fnq(T) {b}\ntemplate<> {inl}int fnq<int>(int);\ntemplate<> {A} {inl}int fnq<int>(int) {{ return 2; }}\nint use() {{ return fnq(1); }}')
    add(attr,'fn-template','on-explicit-inst',f'{T}{inl}int fnq(T) {b}\ntemplate {A} int fnq<int>(int);')
def mem(attr,A):
    add(attr,'member-fn','in-class',f'struct S {{ {A} int fnq(); }};\nint S::fnq() {{ return 1; }}')
    add(attr,'member-fn','out-of-line',f'struct S {{ int fnq(); }};\n{A} int S::fnq() {{ return 1; }}')
    add(attr,'member-fn-of-template','in-class',f'template<class T> struct S {{ {A} int fnq(); }};\ntemplate<class T> int S<T>::fnq() {{ return 1; }}\ntemplate struct S<int>;')
    add(attr,'member-fn-of-template','out-of-line',f'template<class T> struct S {{ int fnq(); }};\ntemplate<class T> {A} int S<T>::fnq() {{ return 1; }}\ntemplate struct S<int>;')
def var(attr,A,ty='int',init=' = 1',tls='',head='',shape='var',suffix=False,ns=False,extra=True):
    b=A+' ' if not suffix else ''; e=' '+A if suffix else ''
    d=lambda on,df=False: f"{b if on else ''}{'' if df else 'extern '}{tls}{ty} vrq{e if on else ''}{init if df else ''};"
    u=f'{ty} *use() {{ return &vrq; }}'
    seq={'first':[d(1),d(0),d(0,1)],'middle':[d(0),d(1),d(0,1)],'def':[d(0),d(0),d(1,1)],'after-def':[d(0),d(0,1),d(1)],
      'block-before':[f'void blk() {{ {d(1)} }}',d(0,1)],'block-between':[d(0),f'void blk() {{ {d(1)} }}',d(0,1)],'block-after':[d(0,1),f'void blk() {{ {d(1)} }}']}
    for p,l in seq.items():
        body='\n'.join(l)
        if ns: body='namespace {\n'+body+'\n}'
        add(attr,shape,p,head+body+('\n'+u if extra else ''))
def vtm(attr,A):
    T='template<class T> '
    add(attr,'var-template','primary-first',f'{T}{A} extern int vrq;\n{T}int vrq = 1;\ntemplate int vrq<int>;')
    add(attr,'var-template','primary-def',f'{T}extern int vrq;\n{T}{A} int vrq = 1;\ntemplate int vrq<int>;')
    add(attr,'var-template','primary-implicit-inst',f'{T}{A} int vrq = 1;\nint *use() {{ return &vrq<int>; }}')
    add(attr,'var-template','primary-to-explicit-spec',f'{T}{A} int vrq = 1;\ntemplate<> int vrq<int> = 2;\nint *use() {{ return &vrq<int>; }}')
    add(attr,'var-template','spec-first',f'{T}int vrq = 1;\ntemplate<> {A} extern int vrq<int>;\ntemplate<> int vrq<int> = 2;\nint *use() {{ return &vrq<int>; }}'.replace(f'{A} extern int',f'{A} int') if 0 else f'{T}int vrq = 1;\ntemplate<> {A} int vrq<int> = 2;\nint *use() {{ return &vrq<int>; }}')
def smem(attr,A,ty='int',init=' = 1',tls='',head=''):
    add(attr,'static-member','in-class',f'{head}struct S {{ {A} static {tls}{ty} vrq; }};\n{tls}{ty} S::vrq{init};\n{ty} *use() {{ return &S::vrq; }}')
    add(attr,'static-member','out-of-line',f'{head}struct S {{ static {tls}{ty} vrq; }};\n{A} {tls}{ty} S::vrq{init};\n{ty} *use() {{ return &S::vrq; }}')
    add(attr,'static-member-of-template','in-class',f'{head}template<class T> struct S {{ {A} static {tls}{ty} vrq; }};\ntemplate<class T> {tls}{ty} S<T>::vrq{init};\ntemplate struct S<int>;')
    add(attr,'static-member-of-template','out-of-line',f'{head}template<class T> struct S {{ static {tls}{ty} vrq; }};\ntemplate<class T> {A} {tls}{ty} S<T>::vrq{init};\ntemplate struct S<int>;')
for a,x in (('section','section("sec_a")'),('weak','weak'),('visibility','visibility("hidden")')):
    A=ga(x); fn(a,A); ftm(a,A); mem(a,A); var(a,A); vtm(a,A); smem(a,A)
for a in ('section','visibility'):
    x={'section':'section("sec_a")','visibility':'visibility("hidden")'}[a]; fn(a,ga(x),pre='inline ',shape='inline-fn')
fn('weak',ga('weak'),pre='inline ',shape='inline-fn')
for a in ('used','retain','used,retain'):
    A=ga(a); fn(a,A,pre='static ',shape='static-fn',use=False); fn(a,A,pre='inline ',shape='inline-fn',use=False); ftm(a,A); mem(a,A); var(a,A,ns=True,extra=False,shape='internal-var'); var(a,A,extra=False); vtm(a,A); smem(a,A)
fn('gnu_inline',ga('gnu_inline'),pre='extern inline ',shape='extern-inline-fn'); fn('gnu_inline',ga('gnu_inline'),pre='inline ',shape='inline-fn'); mem('gnu_inline',ga('gnu_inline')+' inline'); ftm('gnu_inline',ga('gnu_inline'),'inline ')
for a in ('constructor','destructor','constructor(200)','destructor(200)'):
    A=ga(a); fn(a,A,ret='void',par='',body='{ }',use=False); fn(a,A,pre='static ',ret='void',par='',body='{ }',use=False,shape='static-fn'); fn(a,A,pre='inline ',ret='void',par='',body='{ }',use=False,shape='inline-fn'); ftm(a,A)
A=ga('internal_linkage'); fn('internal_linkage',A); fn('internal_linkage',A,pre='inline ',shape='inline-fn'); ftm('internal_linkage',A); mem('internal_linkage',A); var('internal_linkage',A); vtm('internal_linkage',A); smem('internal_linkage',A)
KH='struct K { K(int); ~K(); };\n'; A=ga('init_priority(300)')
var('init_priority',A,ty='K',init='(1)',head=KH); smem('init_priority',A,ty='K',init='(1)',head=KH)
for m in ('initial-exec','local-exec'):
    A=ga(f'tls_model("{m}")'); var('tls_model-'+m,A,tls='thread_local '); smem('tls_model-'+m,A,tls='thread_local ')
A='__asm__("lab_q")'; fn('asm-label',A,suffix=True); fn('asm-label',A,suffix=True,pre='inline ',shape='inline-fn'); var('asm-label',A,suffix=True)
A=ga('selectany'); var('selectany',A); fn('weak-decl-only',ga('weak'),body='{ return 1; }',poss=['first'])
def pre(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.nice(15)
def run(c): return subprocess.run(c,capture_output=True,text=True,timeout=60,env=env,preexec_fn=pre)
S=re.compile(r'fnq|vrq|lab_q')
def objfacts(o):
    t=run(['readelf','-W','-S','-s','-r',o]).stdout; sec={}
    for m in re.finditer(r'^\s+\[\s*(\d+)\]\s+(\S*)\s+(\S+)\s+[0-9a-f]+\s+\S+\s+\S+\s+\S+\s+([A-Za-z]*)\s',t,re.M): sec[m[1]]=(m[2],m[4])
    out=[]
    for m in re.finditer(r'^\s*\d+:\s+\S+\s+\S+\s+(\w+)\s+(\w+)\s+(\w+)\s+(\S+)\s+(\S+)',t,re.M):
        ty,b,v,i,n=m.groups()
        if not S.search(n) or ty in('SECTION','FILE') or n.startswith(('__cxx','_GLOBAL','.')): continue
        s=sec.get(i,(i,''))
        sn=re.sub(r'\.(_Z\S*|fnq\S*|vrq\S*|lab_q)$','',s[0])
        out.append(f"{n}:{b}:{v}:{sn}{'+R' if 'R' in s[1] else ''}")
    ia=sorted({s[0] for s in sec.values() if re.match(r'\.(init|fini)_array|\.[cd]tors',s[0])})
    tl=sorted({m[1] for m in re.finditer(r'R_X86_64_(TLSGD|TLSLD|DTPOFF32|GOTTPOFF|TPOFF32|GOTPC32_TLSDESC)\s+\S+\s+\S*(?:vrq|lab_q)',t)})
    return ' '.join(sorted(out))+(' arr='+','.join(ia) if ia else '')+(' tls='+','.join(tl) if tl else '')
def ir(t):
    o=[]
    for l in t.splitlines():
        if (l.startswith('define') or l.startswith('@')) and S.search(l.split('(')[0]) and not l.startswith(('define internal void @__cxx','@llvm','define internal void @_GLOBAL')):
            l=re.sub(r'#\d+|!\S+ !\d+|!dbg \S+|,? ?!\w+ \S+| \{$|%\w+','',l); l=re.sub(r'noundef ','',l); o.append(l.strip())
        if re.match(r'@llvm\.(used|compiler\.used|global_ctors|global_dtors)',l): 
            o.append(re.sub(r'(section|appending|global|\[\d+ x .*?\]\s)','',l) if not 0 else l)
    return '\n'.join(sorted(o))
def one(n):
    f=f'{D}/{n}.cpp'; open(f,'w').write(P[n]); r={}
    for c,cmd in C.items():
        o=f'{D}/{n}.{c}.o'; a=[*cmd,'-std=c++20','-w','-O0','-fPIC','-c',f,'-o',o]; x=run(a)
        if x.returncode:
            m=re.search(r'error: (.*)',x.stderr+x.stdout); r[c]='error: '+(m[1] if m else f'rc={x.returncode}')
        else: r[c]=objfacts(o); os.remove(o)
        if not c.startswith('g++'):
            x=run([*cmd,'-std=c++20','-w','-O0','-fPIC','-S','-emit-llvm',f,'-o','-']); r[c+'.ir']=ir(x.stdout) if x.returncode==0 else 'error'
    return n,r
if __name__=='__main__':
    F=sys.argv[1] if len(sys.argv)>1 else ''
    N=[n for n in P if F in n]; import json; R={}
    with cf.ThreadPoolExecutor(2) as ex:
        for n,r in ex.map(one,N): R[n]=r
    json.dump(R,open('PROBES/attr.json','w'),indent=1)
    bad={}
    for n,r in R.items():
        d=[l for l in('22','19') if r['kiln'+l]!=r['clang'+l] or r[f'kiln{l}.ir']!=r[f'clang{l}.ir']]
        if d: bad[n]=d
    print(len(N),'programs,',len(bad),'where kiln != clang (object or IR)')
    for n,d in bad.items():
        print('==',n,d); 
        for c in C: print('  ',c,R[n][c])
        for l in d:
            if R[n][f'kiln{l}.ir']!=R[n][f'clang{l}.ir']: print('   IR kiln :',R[n][f'kiln{l}.ir'].replace('\n','\n             ')); print('   IR clang:',R[n][f'clang{l}.ir'].replace('\n','\n             '))
