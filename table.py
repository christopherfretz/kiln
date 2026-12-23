#!/usr/bin/env python3
# Operand form x place. Each program prints one number; class A has the member `x`, class N does not.
# usage: KILN=<kiln++> table.py [full|kiln|k19]    writes the programs to $OUT and the results to $JSON
# Compilers of `full`: kiln++ at levels 19 and 22, clang++-19, clang++-22, g++-14 (all on PATH).
import subprocess,sys,os,resource,itertools,json
from concurrent.futures import ThreadPoolExecutor
KILN=os.environ.get('KILN','kiln++')
W=os.environ.get('OUT','table-out'); os.makedirs(W,exist_ok=True)
PRE='''extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <class U, class...> using F = U;
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
template <class X, class Y> constexpr bool same = false; template <class X> constexpr bool same<X, X> = true;
template <class X, class Y> struct is_same { static constexpr bool value = false; }; template <class X> struct is_same<X, X> { static constexpr bool value = true; };
template <class T> T &&declval() noexcept;
template <class...> constexpr bool always = true;
template <class...> constexpr int cnt() { return 1; }
struct A { int x; }; struct N {};
'''
# operand: (std, expr true for A, ill-formed for N)
OPS={
 'sizeof':(17,'sizeof(V<decltype(T::x)> *) != 0'),
 'sizeof-first':(17,'sizeof(F<int, decltype(T::x)>) == 4'),
 'alignof':(17,'alignof(F<int, decltype(T::x)>) == 4'),
 'is_same':(17,'__is_same(F<int, decltype(T::x)>, int)'),
 'is_same::value':(17,'is_same<void, V<decltype(T::x)>>::value'),
 'var-template':(17,'same<void, V<decltype(T::x)>>'),
 'noexcept':(17,'noexcept(declval<F<int, decltype(T::x)>>())'),
 'noexcept-cast':(17,'noexcept((F<int, decltype(T::x)>)0)'),
 'sizeof...':(17,'P<F<int, decltype(T::x)>, int>::n == 2'),
 'requires':(20,'requires { typename V<decltype(T::x)>; }'),
 'requires-expr':(20,'requires (F<int, decltype(T::x)> i) { i + 1; }'),
 'decltype-call':(17,'sizeof(decltype(declval<F<long, decltype(T::x)>>())) == 8'),
 'cast':(17,'(F<bool, decltype(T::x)>)true'),
 'static_cast':(17,'static_cast<F<bool, decltype(T::x)>>(1)'),
 'braced':(17,'F<bool, decltype(T::x)>{true}'),
 'var-tmpl-id':(17,'always<F<int, decltype(T::x)>>'),
 'fn-tmpl-id':(17,'cnt<F<int, decltype(T::x)>>() == 1'),
 'ctl-dependent':(17,'sizeof(decltype(T::x)) == 4'),
}
PRE2='template <class... Ts> struct P { static constexpr int n = sizeof...(Ts); };\n'
# place: body with ALIAS standing for Et<ARG, long>; prints pos, neg
M='int main() { printf("%d\\n", (int)(XX)); }\n'
PLACES={
 'default-type-arg':('template <class T, class U = @> struct D { U u; };\n','sizeof(D<A>)'),
 'nttp-type':('template <class T, @ = 0> char f(int); template <class T> int f(...);\n','sizeof(f<A>(0)) * 10 + sizeof(f<N>(0))'),
 'nttp-auto-type':('template <class T, class U = @, U u = 7> constexpr int f(int) { return sizeof(u) + u; } template <class T> constexpr int f(...) { return 1; }\n','f<A>(0) * 100 + f<N>(0)'),
 'fn-default-arg':('template <class T, class U = @> char (&f(int))[sizeof(U)]; template <class T> int f(...);\n','sizeof(f<A>(0)) * 10 + sizeof(f<N>(0))'),
 'partial-spec':('template <class T, class = long> struct H { static constexpr int v = 0; }; template <class T> struct H<T, @> { static constexpr int v = 1; };\n','H<A>::v * 10 + H<N>::v'),
 'return-type':('template <class T> @ f(int); template <class T> char f(...);\n','sizeof(f<A>(0)) * 10 + sizeof(f<N>(0))'),
 'base-clause':('struct Bs { long a, b; }; template <class T> struct D : Et<(ARG), Bs> { };\n','sizeof(D<A>)'),
 'member-type':('template <class T> struct D { @ m; char c; };\n','sizeof(D<A>)'),
 'local-var':('template <class T> int f() { @ m = 5; return sizeof(m) * 10 + (int)m; }\n','f<A>()'),
 'var-template-type':('template <class T> @ vt = 5;\n','sizeof(vt<A>) * 10 + (int)vt<A>'),
 'fn-param':('template <class T> char f(T, @ *); template <class T> int f(T, ...);\n','sizeof(f(A{}, (long *)0)) * 10 + sizeof(f(N{}, (long *)0))'),
 'fn-param-value':('template <class T> int f(T, @ v) { return sizeof(v) * 10 + (int)v; }\n','f(A{}, 3)'),
 'alias-in-alias':('template <class T> using Q = @; template <class T, class U = Q<T>> struct D { U u; };\n','sizeof(D<A>)'),
 'member-typedef':('template <class T> struct D { using type = @; };\n','sizeof(typename D<A>::type)'),
 'trailing-return':('template <class T> auto f(int) -> @; template <class T> char f(...);\n','sizeof(f<A>(0)) * 10 + sizeof(f<N>(0))'),
 'lambda-return':('template <class T> int f() { auto l = [](T) -> @ { return 3; }; return sizeof(l(T{})) * 10 + (int)l(T{}); }\n','f<A>()'),
 'pack':('template <class... T> struct D { }; template <class T, class U> struct D<T, U> { U u; }; template <class T> using Q = D<T, @>;\n','sizeof(Q<A>)'),
 'friend':('template <class T> struct D { friend int hh(D, @ v) { return sizeof(v) * 10 + (int)v; } };\n','hh(D<A>{}, 3)'),
 'same<U,long>':('template <class T, class U = @> constexpr int k = same<U, long> ? 1 : 2;\n','k<A>'),
 'is_same-body':('template <class T, class U = @> int g(T) { return same<U, long> ? sizeof(U) : 9; }\n','g(A{})'),
 'overload-on-type':('int ov(long) { return 1; } int ov(...) { return 2; } template <class T> int f() { @ v = 1; return ov(v); }\n','f<A>()'),
 # E<true, T> has no `type`: must be ill-formed / removed
 'no-type-class':('template <class T, class U = En<(ARG), long>> struct D { U u; }; D<A> d;\n','1'),
 'no-type-overload':('template <class T, En<(ARG), long> = 0> char f(T); template <class T> int f(...);\n','sizeof(f<A>(A{}))'),
 # plain, non-dependent use elsewhere
 'poison-plain-member':('template <class T, class U = @> struct Unused; struct S { Et<true, long> m; };\n','sizeof(S)'),
 'poison-plain-sizeof':('template <class T, class U = @> struct Unused;\n','sizeof(Et<true, long>)'),
 'poison-other-template':('template <class T, class U = @> struct Unused; template <class T, class U = Et<sizeof(T) == 4, long>> struct D2 { U u; };\n','sizeof(D2<A>)'),
 'poison-plain-overload':('template <class T, class U = @> struct Unused; char ov(long); int ov(...); Et<true, long> pv();\n','sizeof(ov(pv()))'),
}
C20={
 'concept-arg':('template <class X> concept Lg = same<X, long>; template <class T> concept K = Lg<@>;\n','K<A> * 10 + K<N>'),
 'requires-clause':('template <class T> requires (sizeof(@) == 8) char f(int); template <class T> int f(...);\n','sizeof(f<A>(0)) * 10 + sizeof(f<N>(0))'),
}
DG={'deduction-guide':('template <class X> struct G { X x; template <class Y> G(Y); }; template <class T> G(T) -> G<@>;\n','sizeof(G(A{}))')}
def lim(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
def run(cmd,t=90):
    try:
        p=subprocess.run(cmd,capture_output=True,text=True,timeout=t,preexec_fn=lim); return p.returncode,p.stdout,p.stderr
    except subprocess.TimeoutExpired: return 'TIMEOUT','',''
def one(job):
    name,src,std,comp,cmd=job
    d=f'{W}/{name}.{comp}'
    cpp=f'{W}/{name}.cpp'
    rc,o,e=run(cmd+[f'-std=c++{std}',cpp,'-o',d])
    if rc!=0:
        low=e.lower()
        if rc=='TIMEOUT': r='TIMEOUT'
        elif 'internal compiler error' in low or 'panicked' in low or (isinstance(rc,int) and rc<0): r='ICE'
        elif 'undefined reference' in e or 'undefined symbol' in e: r='LINK'
        else: r='reject'
        first=next((l for l in e.splitlines() if 'error' in l.lower() or 'undefined' in l),'')
        return name,comp,r,first
    rc,o,e=run([d],10); 
    try: os.remove(d)
    except OSError: pass
    return name,comp,(o.strip() if rc==0 else f'RUN{rc}'),''
def main():
    mode=sys.argv[1] if len(sys.argv)>1 else 'full'
    comps={'k19':[KILN,'-fclang-compat=19'],'k22':[KILN,'-fclang-compat=22'],'c19':['clang++-19'],'c22':['clang++-22'],'g14':['g++-14']}
    if mode=='k19': comps={'k19':comps['k19']}
    if mode=='kiln': comps={k:comps[k] for k in('k19','k22')}
    jobs=[]
    En='template <bool, class T> struct En0 {}; template <class T> struct En0<false, T> { using type = T; }; template <bool B, class T> using En = typename En0<B, T>::type;\n'
    for on,(ostd,ex) in OPS.items():
        for pn,(body,xx) in {**PLACES,**C20,**DG}.items():
            stds=(17,20) if ostd==17 and pn not in C20 else (20,)
            for std in stds:
                name=f'{on}__{pn}__{std}'.replace('/','_').replace('<','(').replace('>',')').replace(' ','')
                b=body.replace('@','Et<(ARG), long>').replace('ARG',ex)
                open(f'{W}/{name}.cpp','w').write(PRE+PRE2+En+b+M.replace('XX',xx))
                for c,cmd in comps.items(): jobs.append((name,None,std,c,cmd))
    res={}
    with ThreadPoolExecutor(8) as ex:
        for n,c,r,f in ex.map(one,jobs): res.setdefault(n,{})[c]=(r,f)
    json.dump(res,open(os.environ.get('JSON','table.json'),'w'),indent=0)
    print(len(res),'programs')
main()
