# cond_a.py <kiln++> [std] [level]: each place x {polymorphic, not} x {evaluated, unevaluated wrapper} x kind x ref/obj.
# Instantiation: a static_assert in the initializer. Capture: closure size through a template argument, printed as an error text.
import subprocess,sys,itertools,concurrent.futures as F
K=sys.argv[1]; STD=sys.argv[2] if len(sys.argv)>2 else '20'; LV=sys.argv[3] if len(sys.argv)>3 else '22'
T='--target=x86_64-unknown-linux-gnu'
PRE='''namespace std { class type_info { public: virtual ~type_info(); const char *name() const; }; }
struct S { %s int m; }; struct W { S p; }; template<class T> struct No { static_assert(sizeof(T) == 0, "INST"); static S s; static S &r; };
S &g(int); S &nm(const char *); S &sz(unsigned long); struct Q { virtual ~Q(); }; Q &q(const char *); Q &qz(unsigned long);
'''
KIND={'vt':('template<class T> S AMPx = INIT;','x<int>'),'mvt':('struct M { template<class T> static inline S AMPx = INIT; };','M::x<int>'),
 'sm':('template<class T> struct A { static S AMPx; }; template<class T> S AMPA<T>::x = INIT;','A<int>::x'),
 'ism':('template<class T> struct A { static inline S AMPx = INIT; };','A<int>::x')}
WRAP={'eval':'(void)typeid(E)','comma':'(void)typeid((0, E))','deref':'(void)typeid(*&E)','cond':'(void)typeid(b ? E : E)','nested':'(void)typeid(q(typeid(E).name()))',
 'sizeof':'(void)sizeof(typeid(E))','noexcept':'(void)noexcept(typeid(E))','decltype':'(void)sizeof(decltype(typeid(E)))','alignof':'(void)__alignof__(typeid(E))',
 'sizeof_nested':'(void)sizeof(typeid(q(typeid(E).name())))','typeid_sizeof':'(void)typeid(qz(sizeof(typeid(E))))','typeid_ptr':'(void)typeid(&E)','typeid_val':'(void)typeid(E.m)','noexcept_name':'(void)noexcept(typeid(E).name())'}
PLACE={'fn':'void f(bool b) { X; }','lambda':'void f(bool b) { [=] { X; }(); }','genlambda':'void f(bool b) { [=](auto) { X; }(0); }','uncalled_genlambda':'void f(bool b) { (void)[=](auto) { X; }; }',
 'tmpl':'template<class T> void h(bool b) { X; } template void h<int>(bool); template void h<long>(bool);','tmpl_never':'template<class T> void h(bool b) { X; }',
 'cls_tmpl':'template<class T> struct H { void f(bool b) { X; } }; void f() { H<int>().f(true); }','discarded':'void f(bool b) { if constexpr (false) { X; } }',
 'defarg_used':'bool b; void h(int i = ((X), 0)) {} void f() { h(); }','defarg':'bool b; void h(int i = ((X), 0)) {}','dmi_used':'bool b; struct H { int i = ((X), 0); }; void f() { H h; }','static_assert':'constexpr bool b = true; static_assert(((X), 1));'}
rows=[]
for (kn,(d,e)),amp,poly,(wn,w),(pn,pl) in itertools.product(KIND.items(),('&',''),(1,0),WRAP.items(),PLACE.items()):
    s=PRE%('virtual ~S();' if poly else '')+d.replace('AMP',amp).replace('INIT','No<T>::r' if amp else 'No<T>::s')+'\n'+pl.replace('X',w.replace('E',e))
    rows.append((f"{kn}/{'ref' if amp else 'obj'}/{'poly' if poly else 'mono'}/{wn}/{pn}",s))
CW=['typeid(E)','typeid((0, E))','sizeof(typeid(E))','noexcept(typeid(E))','typeid(&E)','typeid(q(typeid(E).name()))','typeid(qz(sizeof(typeid(E))))','sizeof(typeid(q(typeid(E).name())))','(void)sizeof(decltype(typeid(E)))']
CE={'call':'g(n)','ref':'r','obj':'o','bind':'g(y)','cint':'g(ci)','cref':'cr','this':'*this','mem':'mem','me':'me()'}
for poly,(cn,ce),(i,w),intro,wrap in itertools.product((1,0),CE.items(),enumerate(CW),('[&]','[=]','[&](auto)','[=, this]','[]'),('fn','tmpl','nested')):
    body=f"{w.replace('E',ce)};" if w[0]=='(' else f"(void){w.replace('E',ce)};"
    call='(0)' if 'auto' in intro else '()'
    l=f"auto l = {intro} {{ {body} }}; l{call};" if wrap!='nested' else f"auto l = [&] {{ {intro} {{ {body} }}{call}; }}; l();"
    s=PRE%('virtual ~S();' if poly else '')+f"extern S gs; template<int N> struct Z; struct Two {{ int x, y; }};\nstruct C : S {{ S mem; C &me();\n{'template<class T> ' if wrap=='tmpl' else ''}void f(int n, S &r) {{ S o; const int ci = 3; S &cr = gs; Two two{{1, 2}}; auto [x, y] = two;\n{l}\nZ<sizeof(l)> z; }} }};\n"+('template void C::f<int>(int, S &);' if wrap=='tmpl' else '')
    rows.append((f"cap/{'poly' if poly else 'mono'}/{cn}/{i}:{w}/{intro}/{wrap}",s))
def comp(c,s):
    r=subprocess.run(c+[T,'-std=c++'+STD,'-w','-fsyntax-only','-ferror-limit=0','-x','c++','-'],input=s,capture_output=True,text=True)
    return [r.returncode if r.returncode>1 or r.returncode<0 else r.returncode]+[l.split('error: ')[1] for l in r.stderr.splitlines() if 'error: ' in l]
def job(a): return a,comp(['clang++-'+LV],a[1]),comp([K,'-fclang-compat='+LV],a[1])
bad=inst=0; un=0
with F.ThreadPoolExecutor(8) as p:
    for (n,s),c,k in p.map(job,rows):
        isI=any('INST' in str(x) for x in c); inst+=isI
        if '/mono/' in n and isI: print('clang instantiates a non-polymorphic operand',n)
        if c!=k: bad+=1; print('DIFF',n,'| clang',[x if isinstance(x,int) else x[:90] for x in c][:3],'| kiln',[x if isinstance(x,int) else x[:90] for x in k][:3])
print(f'{len(rows)} rows std {STD} level {LV}: {inst} instantiate with clang, {bad} differ')
