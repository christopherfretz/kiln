# program generator for WP-5903: gen(name) -> (ext, text)
FA={'asm':None,'section':'section("S")','weak':'weak','hidden':'visibility("hidden")','ctor':'constructor(200)','dtor':'destructor(200)','used':'used','retain':'retain'}
VA={'asm':None,'section':'section("S")','weak':'weak','hidden':'visibility("hidden")','used':'used','retain':'retain','aligned':'aligned(64)'}
def decl(kind,a,ext=''):
    A=(FA if kind=='fn' else VA)[a] if a else None
    ent='int f(void)' if kind=='fn' else 'extern int v'
    if a=='asm': return f'{ext}{ent} __asm__("L");'
    return (f'__attribute__(({A})) ' if A else '')+f'{ext}{ent};'
def item(k,kind,a,i,c):
    D=decl(kind,a); P=decl(kind,None); u='f()' if kind=='fn' else 'v'
    if a=='used':   # observable only on an entity the unit need not emit
        q='static ' if c else 'inline '
        if k=='D': return q+('int f(void) { return 1; }' if kind=='fn' else 'int v = 1;')
        if c and k=='P': return 'static int f(void);' if kind=='fn' else 'static int v;'
        if c and k=='A': return '__attribute__((used)) '+('static int f(void);' if kind=='fn' else 'static int v;')
    if k=='P': return P
    if k=='A': return D
    if k=='D': return 'int f(void) { return 1; }' if kind=='fn' else 'int v = 1;'
    if k=='U': return f'int us{i}(void) {{ return {u}; }}'
    if k=='B': return f'int ub{i}(void) {{ {D} return {u}; }}'
    if k=='b': return f'void un{i}(void) {{ {D} }}'
    if k=='C': return f'int uc{i}(void) {{ {P} return {u}; }}'
    if k=='c': return f'void uk{i}(void) {{ {P} }}'
    if k=='Bi':return f'{"static " if c else ""}inline int ui{i}(void) {{ {D} return {u}; }}'
    if k=='E': return ''.join(f'int ue{j}(void) {{ return {"ui%d()"%j}; }}' for j in range(i) )
    if k=='N': return f'int ub{i}(void) {{ {{ {D} return {u}; }} }}'
    if k=='BP':return f'int ub{i}(void) {{ {D} {{ {P} return {u}; }} }}'     # attributed, then plain inside, use through the plain one
    if k=='PB':return f'int ub{i}(void) {{ {P} {{ {D} }} return {u}; }}'
    if c: return None
    F=D.replace('int f','friend int f',1)
    if k=='M': return f'struct M{i} {{ int u() {{ {D} return {u}; }} }};'
    if k=='La':return f'auto l{i} = [] {{ {D} return {u}; }};'
    if k=='Gu':return f'auto g{i} = [](auto) {{ {D} return {u}; }};'
    if k=='Gi':return f'auto g{i} = [](auto) {{ {D} return {u}; }}; int gv{i} = g{i}(1);'
    if k=='Tu':return f'template<class T> int tu{i}() {{ {D} return {u}; }}'
    if k=='Ti':return f'template<class T> int tu{i}() {{ {D} return {u}; }} int tc{i}() {{ return tu{i}<int>(); }}'
    if k=='Ta':return f'template<class T> auto tu{i}() {{ {D} return {u}; }} int tc{i}() {{ return tu{i}<int>(); }}'
    if k=='Tx':return f'template<class T> int tu{i}() {{ {D} return {u}; }} template int tu{i}<int>();'
    if k=='Ts':return f'template<class T> int tu{i}(); template<> int tu{i}<int>() {{ {D} return {u}; }}'
    if k=='Td':return f'template<class T> int tu{i}() {{ if constexpr (sizeof(T) == 1) {{ {D} return {u}; }} return 0; }} int tc{i}() {{ return tu{i}<int>(); }}'
    if k=='Mu':return f'template<class T> struct M{i} {{ int u() {{ {D} return {u}; }} }};'
    if k=='Mi':return f'template<class T> struct M{i} {{ int u() {{ {D} return {u}; }} }}; int mc{i}() {{ return M{i}<int>().u(); }}'
    if k=='Mx':return f'template<class T> struct M{i} {{ int u() {{ {D} return {u}; }} }}; template struct M{i}<int>;'
    if kind!='fn': return None
    if k=='F': return f'struct F{i} {{ {F} }};'
    if k=='Fp':return f'struct F{i} {{ friend int f(void); }};'
    if k=='Fu':return f'template<class T> struct F{i} {{ {F} }};'
    if k=='Fi':return f'template<class T> struct F{i} {{ {F} }}; F{i}<int> fo{i};'
    if k=='Fx':return f'template<class T> struct F{i} {{ {F} }}; template struct F{i}<int>;'
    if k=='Fl':return f'void fl{i}() {{ {P} struct Q {{ {F} }}; }}'
    raise KeyError(k)
def text(kind,a,seq,c):
    out=[]
    for i,k in enumerate(seq.split('-')):
        s=item(k,kind,a,i,c)
        if s is None: return None
        out.append(s)
    # emit users of deferred inline functions at the end
    for i,k in enumerate(seq.split('-')):
        if k=='Bi': out.append(f'int ue{i}(void) {{ return ui{i}(); }}')
    return '\n'.join(out)+'\n'
POS=['A','B','b','Bi','N','BP','PB','M','La','Gu','Gi','Tu','Ti','Ta','Tx','Ts','Td','Mu','Mi','Mx','F','Fu','Fi','Fx','Fl']
ORD=['P-X-D','X-D','P-D-X','P-X-P-D','X-P-D','X-C-D','C-X-D','P-U-X-D','P-X-U-D','P-X-Fp-D','X-Fp-D']

# --- friends that name a specialization of a function template
SORD=['T0-S-X-Sd','T0-Sd-X','T0-S-Sd-X','T0-X-Sd','T1-X-U','T1-U-X','T1-X-Xd','T1-Xd-X','T1-Xe-X-U','T1-X','T0-S-X-S-Sd','T0-S-X-U-Sd']
SPOS=['SA','Fn','Fu','Fi','Fx','Du','Di','Dx','Mi']
def sitem(k,a,i):
    A='' if a=='asm' else f'__attribute__(({FA[a]})) '; L=' __asm__("L")' if a=='asm' else ''
    fr=lambda t: f'friend {A}int probe<{t}>(){L};'
    B={'T0':'template <class U> int probe();','T1':'template <class U> int probe() { return 2; }','S':'template <> int probe<int>();','Sd':'template <> int probe<int>() { return 1; }',
       'Xd':'template int probe<int>();','Xe':'extern template int probe<int>();','U':f'int us{i}() {{ return probe<int>(); }}','SA':f'template <> {A}int probe<int>(){L};',
       'Fn':f'struct K{i} {{ {fr("int")} }};','Fu':f'template <class T> struct K{i} {{ {fr("int")} }};','Du':f'template <class T> struct K{i} {{ {fr("T")} }};'}
    B['Fi']=B['Fu']+f' K{i}<int> ko{i};'; B['Fx']=B['Fu']+f' template struct K{i}<int>;'; B['Di']=B['Du']+f' K{i}<int> ko{i};'; B['Dx']=B['Du']+f' template struct K{i}<int>;'
    B['Mi']=f'template <class T> struct K{i} {{ template <class V> struct N {{ {fr("T")} }}; }}; K{i}<int>::N<char> ko{i};'
    return B[k]
def stext(a,seq): return '\n'.join(sitem(k,a,i) for i,k in enumerate(seq.split('-')))+'\n'
