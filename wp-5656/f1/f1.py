#!/usr/bin/env python3
# f1.py <std> <name=compiler>...: `typeid(X)` in constant-evaluated places, alone and nested in an unevaluated operand.
# Observers: INST = the initializer's static_assert fired (instantiated); size = closure size. Twin rows name X without `typeid`.
import sys,os,subprocess,resource,itertools,concurrent.futures as F
STD=sys.argv[1]; K=[a.split('=',1) for a in sys.argv[2:]]
PRE='''namespace std { class type_info { public: virtual ~type_info(); const char *name() const; }; }
struct S { %s int m; }; template<class T> struct No { static_assert(sizeof(T) == 0, "INST"); static S s; static S &r; };
S &g(int); template<int N> struct Z; template<int N> struct Y {}; template<bool> using V = int;
'''
KIND={'vr':('template<class T> S &x = No<T>::r;','x<int>'),'vo':('template<class T> S x = No<T>::s;','x<int>'),'ce':('template<class T> constexpr S *x = &No<T>::r;','*x<int>'),
 'sr':('template<class T> struct A { static S &x; }; template<class T> S &A<T>::x = No<T>::r;','A<int>::x'),'so':('template<class T> struct A { static S x; }; template<class T> S A<T>::x = No<T>::s;','A<int>::x')}
C='(true || &%s != nullptr)'
# places of the constant expression C: (needs C++20, text at namespace scope, text usable in a template definition as a statement)
PL={'bound':'int a%[C]; ','static_assert':'static_assert(C, "");','targ':'Y<C> y;','noexcept_spec':'void h() noexcept(C);','enum':'enum { e = C };','bitfield':'struct B { int b : C; };',
 'sizeof_bound':'int z = sizeof(int[C]);','decltype_bound':'decltype(static_cast<int(*)[C]>(nullptr)) p;','decltype_new':'decltype(new int[2][C]) q;','sizeof_targ':'int z = sizeof(Y<C>);','decltype_targ':'decltype(Y<C>{}) y;',
 'sizeof_plain':'int z = sizeof(int(C));','decltype_list':'decltype(int{C}) *q;','sizeof_list':'int z = sizeof(int{C});','sizeof_boundlist':'int z = sizeof(int[int{C}]);','noexcept_op':'bool z = noexcept(C);','noexcept_bound':'bool z = noexcept(static_cast<int(*)[C]>(nullptr));',
 'sizeof_boundsizeof':'int z = sizeof(int[sizeof(int(C))]);','typeid_bound':'auto &z = typeid(int[C]);',
 'sizeof_alias':'int z = sizeof(V<C>);','cast_noexc':'decltype(static_cast<void(*)() noexcept(C)>(nullptr)) q;',
 'req_nested':'static_assert(requires { requires C; });','req_simple':'static_assert(requires { C; });','req_noexc':'static_assert(requires { { C } noexcept; });','concept':'template<class U> concept Q = C; static_assert(Q<int>);','req_clause':'template<class U> requires C void h(U); void h2() { h(1); }',
 'sizeof_req_nested':'int z = sizeof(requires { requires C; });','lambda_param':'int z = sizeof([](int(*)[C]) {});','sizeof_lambda_body':'int z = sizeof([] { int a[C]; });','sizeof_lambda_req':'int z = sizeof([]() requires C {});','sizeof_lambda_noexc':'int z = sizeof([]() noexcept(C) {});'}
C20={'req_nested','req_simple','req_noexc','concept','req_clause','sizeof_req_nested','lambda_param','sizeof_lambda_body','sizeof_lambda_req','sizeof_lambda_noexc'}
rows=[]
for (kn,(d,e)),(pn,pl),poly,tw,where in itertools.product(KIND.items(),PL.items(),(1,0),('typeid','typeid_g','plain'),('ns','tmpl','tmpl_never')):
    if pn in C20 and STD=='17': continue
    if where!='ns' and pn in ('concept','req_clause'): continue
    x={'typeid':f'typeid({e})','typeid_g':f'typeid((g(0), {e}))','plain':f'({e})'}[tw]
    c=(C%x) if tw!='plain' else f'(true || &{x} != nullptr)'
    t=pl.replace('%[C]','[C]').replace('C',c) if pn not in('concept',) else pl.replace(' C;',f' {c};')
    if where!='ns': t='template<class W> void w() { '+t.replace('void h()','void h()')+' }'+(' template void w<int>();' if where=='tmpl' else '')
    rows.append((f"{pn}/{kn}/{'poly' if poly else 'mono'}/{tw}/{where}",PRE%('virtual ~S();' if poly else '')+d+'\n'+t+'\n'))
CAP={'bound':'int a[C]; (void)a;','sizeof_bound':'(void)sizeof(int[C]);','decltype_bound':'decltype(static_cast<int(*)[C]>(nullptr)) p; (void)p;','sizeof_plain':'(void)sizeof(int(C));','sizeof_list':'(void)sizeof(int{C});','targ':'Y<C> y; (void)y;','sizeof_targ':'(void)sizeof(Y<C>);','static_assert':'static_assert(C, "");','noexcept_op':'(void)noexcept(C);','req_nested':'(void)requires { requires C; };','eval':'(void)(C);'}
for (pn,pl),(cn,ce),poly,tw,intro,where in itertools.product(CAP.items(),{'call':'g(n)','ref':'r','obj':'o','this':'*this','mem':'mem'}.items(),(1,0),('typeid','plain'),('[&]','[=]','[&](auto)'),('fn','tmpl')):
    if pn=='req_nested' and STD=='17': continue
    c=C%(f'typeid({ce})' if tw=='typeid' else f'({ce})')
    s=PRE%('virtual ~S();' if poly else '')+"struct D : S { S mem; "+('template<class T> ' if where=='tmpl' else '')+f"void f(int n, S &r) {{ S o; auto l = {intro} {{ {pl.replace('C',c)} }}; l({'0' if 'auto' in intro else ''}); Z<sizeof(l)> z; }} }};"+(' template void D::f<int>(int, S &);' if where=='tmpl' else '')+'\n'
    rows.append((f"cap/{pn}/{cn}/{'poly' if poly else 'mono'}/{tw}/{intro}/{where}",s))
lim=lambda: resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
def comp(k,s):
    c=k.split(','); r=subprocess.run([c[0],*c[1:],'--target=x86_64-unknown-linux-gnu','-std=c++'+STD,'-w','-fsyntax-only','-ferror-limit=0','-x','c++','-'],input=s,capture_output=True,text=True,preexec_fn=lim,timeout=60)
    if r.returncode not in (0,1): return 'rc%d'%r.returncode
    e=[l.split('error: ')[1] for l in r.stderr.splitlines() if 'error: ' in l]
    z=[x[x.index('Z<'):].split('>')[0] for x in e if "'Z<" in x]
    return ('INST' if any('INST' in x for x in e) else 'no')+(' '+z[0] if z else '')+('' if all('INST' in x or "'Z<" in x for x in e) else ' +err')
def job(r): return r,[comp(k,r[1]) for _,k in K]
os.makedirs('out',exist_ok=True); n={}
with F.ThreadPoolExecutor(8) as p:
    for (nm,s),v in p.map(job,rows):
        print(nm,'|',' | '.join(f'{k}:{x}' for (k,_),x in zip(K,v)))
        open('out/'+nm.replace('/','_').replace(' ','')+f'-{STD}.cpp','w').write(s)
print(len(rows),'rows')
