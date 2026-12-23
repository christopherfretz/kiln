#!/usr/bin/env python3
"""gen_matrix.py <outdir>: closures x positions x lost names x calls (the round 2 matrix).
Each program is <pos>-<name>-<head>-<calls>.<std>.cpp. A program may be ill-formed: the runner compares its verdict with main's and with records off."""
import sys,os
O=sys.argv[1]; os.makedirs(O,exist_ok=True)
PRE='''template <class T> T dv();
template <class T> struct Id { using type = T; };
struct S { using type = S; int size; };
struct Q { using type = Q; int size; };
template <int N> struct K { static constexpr int v = N; };
'''
# return type of the closure's call operator, U the parameter's class
NAMES={
 # the qualified destructor name has no entry in the table
 'lost':  ('decltype(sizeof(int[requires { dv<U *>()->U::nope::~nope(); } ? 1 : -1]))',20),
 'lostok':('decltype(sizeof(int[!requires { dv<U *>()->U::nope::~nope(); } ? 1 : -1]))',20),
 'refl':  ('decltype((void)^^U::nope, 0)',26),
 'reflok':('decltype((void)^^U::size, 0)',26),
 'memb':  ('decltype(p->nope)',20),
 'membok':('decltype(p->size)',20),
}
# template head of the closure; F2's shapes put a closure into the head
HEADS={
 'plain':'class U',
 'nttp': 'class U, decltype([](U *) { return 0; }) = {}',
 'req':  'class U, class V = decltype([](U *q) -> decltype(q->size) { return 0; })',
}
def clo(n,h): return f'[]<{HEADS[h]}>(U *p) -> {NAMES[n][0]} {{ return 0; }}'
def call(n,h,t='T'): return f'{clo(n,h)}(dv<{t} *>())'
# position: (declarations, one use for type X with tag i)
def P(n,h):
    c=call(n,h); cS=call(n,h,'S')
    return {
 'partial':  (f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, decltype((void)({c}))> {{ static constexpr int v = 1; }};','constexpr int a{i} = P<{X}>::v;'),
 'partialty':(f'template <class T, class = int> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, decltype({c})> {{ static constexpr int v = 1; }};','constexpr int a{i} = P<{X}>::v;'),
 'varpart':  (f'template <class T, class = void> constexpr int V = 0;\ntemplate <class T> constexpr int V<T, decltype((void)({c}))> = 1;','constexpr int a{i} = V<{X}>;'),
 'fnret':    (f'template <class T> constexpr auto f(T) -> decltype((void)({c}), 0) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'fnretcl':  (f'template <class T> constexpr auto f(T) -> decltype({clo(n,h)}(dv<T *>())) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'fnparm':   (f'template <class T> constexpr int f(T, decltype((void)({c}), 0)) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}}, 0);'),
 'alias':    (f'template <class T> using al = decltype((void)({c}), 0);','{X} *b{i}; al<{X}> a{i} = 0;'),
 'aliasfn':  (f'template <class T> using al = decltype((void)({c}));\ntemplate <class T> constexpr int f(al<T> *) {{ return 1; }}\ntemplate <class T> constexpr int f(...) {{ return 0; }}','constexpr int a{i} = f<{X}>(nullptr);'),
 'aliaspart':(f'template <class T> using al = decltype((void)({c}));\ntemplate <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, al<T>> {{ static constexpr int v = 1; }};','constexpr int a{i} = P<{X}>::v;'),
 'defarg':   (f'template <class T, class = decltype((void)({c}), 0)> struct A {{}};','A<{X}> a{i};'),
 'defargfn': (f'template <class T, class = decltype((void)({c}), 0)> constexpr int f(T) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'defargal': (f'template <class T, class = decltype((void)({c}), 0)> using al = T;','al<{X}> a{i};'),
 'defargval':(f'template <class T, int = ((void)sizeof({c}), 0)> struct A {{}};','A<{X}> a{i};'),
 'nttpty':   (f'template <class T, decltype((void)({c}), 0) N> struct B {{}};','B<{X}, 1> a{i};'),
 'nttpfn':   (f'template <class T, decltype((void)({c}), 0) N = 0> constexpr int f(T) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'reqfn':    (f'template <class T> requires (sizeof({c}) != 0) constexpr int f(T) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'reqtrail': (f'template <class T> constexpr int f(T) requires requires {{ {c}; }} {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'reqclass': (f'template <class T> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> requires (sizeof({c}) != 0) struct P<T> {{ static constexpr int v = 1; }};','constexpr int a{i} = P<{X}>::v;'),
 'concept':  (f'template <class T> concept C = requires {{ {c}; }};\ntemplate <C T> constexpr int f(T) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}','constexpr int a{i} = f({X}{{}});'),
 'expl':     (f'template <class T> struct P {{ static constexpr int v = 0; }};\ntemplate <> struct P<decltype({clo(n,h)})> {{ static constexpr int v = 1; }};\ntemplate <class U> constexpr auto g(U u, int) -> decltype(u(dv<S *>())) {{ return 1; }}\ntemplate <class U> constexpr int g(U, ...) {{ return 0; }}','constexpr int a{i} = g({CL}, 0);'),
 'explvar':  (f'template <class U> constexpr auto g(U u, int) -> decltype(u(dv<S *>())) {{ return 1; }}\ntemplate <class U> constexpr int g(U, ...) {{ return 0; }}\ntemplate <class U> constexpr int W = 0;\ntemplate <> constexpr int W<decltype({clo(n,h)})> = g({clo(n,h)}, 0);','constexpr int a{i} = W<{X}>;'),
 'explfn':   (f'template <class T> constexpr int f(T) {{ return 0; }}\ntemplate <> constexpr int f(decltype({clo(n,h)})) {{ return 1; }}\ntemplate <class U> constexpr auto g(U u, int) -> decltype(u(dv<S *>())) {{ return 1; }}\ntemplate <class U> constexpr int g(U, ...) {{ return 0; }}','constexpr int a{i} = g({CL}, 0) + f({X}{{}});'),
 'member':   (f'template <class T> struct M {{ template <class T2> static constexpr auto f(T2) -> decltype((void)({call(n,h,"T2")}), 0) {{ return 1; }} static constexpr int f(...) {{ return 0; }} }};','constexpr int a{i} = M<{X}>::f({X}{{}});'),
 'memalias': (f'template <class T> struct M {{ template <class T2> using al = decltype((void)({call(n,h,"T2")}), 0); }};\ntemplate <class T> constexpr int f(typename M<T>::template al<T> *) {{ return 1; }}\ntemplate <class T> constexpr int f(...) {{ return 0; }}','constexpr int a{i} = f<{X}>(nullptr);'),
 'noexc':    (f'template <class T> constexpr int f(T) noexcept(sizeof({c}) != 0) {{ return 1; }}','{X} *b{i}; int a{i} = f({X}{{}});'),
 'base':     (f'template <class T> struct D : K<(int)sizeof({c})> {{}};','D<{X}> a{i};'),
 'varinit':  (f'template <class T> constexpr int V = sizeof({c});','int a{i} = V<{X}>;'),
 'guide':    (f'template <class T> struct G {{ constexpr G(...) {{}} }};\ntemplate <class T> G(T) -> G<decltype((void)({c}), 0)>;\nG(int, int, int) -> G<int>;','template <class Y> constexpr int h{i}(Y y) {{ if constexpr (requires {{ G(y); }}) return 1; else return 0; }}\nconstexpr int a{i} = h{i}({X}{{}});'),
 }
USES={'once':['S'],'twice':['S','S'],'three':['S','Q','S','int']}
n=0
for nm in NAMES:
    for h in HEADS:
        for pos,(decl,use) in P(nm,h).items():
            for u,xs in USES.items():
                body=''.join(use.format(i=i,X=x,CL=clo(nm,h))+'\n' for i,x in enumerate(xs))
                std=NAMES[nm][1]
                open(f'{O}/{pos}-{nm}-{h}-{u}.c++{std}.cpp','w').write(PRE+decl+'\n'+body); n+=1
print(n)
