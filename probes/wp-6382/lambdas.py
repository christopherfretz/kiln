#!/usr/bin/env python3
"""A pack pattern that holds a lambda, or stands in one: 188 + 416 = 604 programs (WP-6382).
lambdas.py <out folder>   writes 188 programs to <out>/l1 and 416 to <out>/l2, named <form>.<operand>.cpp."""
import os, sys
from places import PRE as PLACES
PRE = PLACES.rstrip('\n') + '''
template <bool B> constexpr int bv = B ? 5 : 3; template <bool B> concept Cp = B; template <class X> int take(X) { return sizeof(X); }
struct Vb { virtual ~Vb() {} };
'''
def write(folder, P, OPS):
    os.makedirs(folder, exist_ok=True)
    for p in P:
        for o, a in OPS.items():
            with open(f'{folder}/{p}.{o}.cpp', 'w') as f: f.write(PRE + P[p].replace('ARG', a) + '\nint main() { return g<A, A2>(); }\n')
    return len(P) * len(OPS)
out = sys.argv[1]
D='V<decltype(T::x)>'; OPS={'tr':f'__is_same({D}, void)','sz':f'sizeof({D} *) == 8','cf':f'cf<__is_same({D}, void)>()','fb':f'sizeof(fb<__is_same({D}, void)>(0)) == 8'}
c='Ct<(ARG), long, char>'
B0={ # lambda body whose pack is expanded OUTSIDE the lambda
'using':f'using X = {c}; return (int)sizeof(X);','var':f'{c} v = 1; return (int)sizeof(v);','varauto':f'auto v = {c}(1); return (int)sizeof(v);',
'static_assert':f'static_assert(sizeof({c}) == 8); return 4;','ifc':f'if constexpr (ARG) return 4; else return 5;','ifcbv':f'if constexpr (bv<(ARG)> == 5) return 4; else return 5;',
'bv':f'return bv<(ARG)>;','boxv':f'return Bo<(ARG)>::v ? 6 : 7;','bocall':f'return Bo<(ARG)>::f() ? 6 : 7;','cfc':f'return cf<(ARG)>() ? 6 : 7;','stmtcall':f'cf<(ARG)>(); return 3;',
'concept':f'return Cp<(ARG)> ? 6 : 7;','new':f'auto *p = new {c}(3); int r = *p; delete p; return r;','cast':f'return take(static_cast<{c}>(1));','cstyle':f'return take(({c})1);',
'local':f'struct Q : Hold<{c}> {{}}; return (int)sizeof(Q);','localmem':f'struct Q {{ {c} m; }}; return (int)sizeof(Q);','arr':f'char a[bv<(ARG)>]; return (int)sizeof(a);',
'case':f'switch (5) {{ case bv<(ARG)>: return 4; default: return 5; }}','ptm':f'return Hold<{c}>().m();','stm':f'return Hold<{c}>::sm();','sv':f'return Hold<int>::sv<{c}>;','trait':f'return __is_same({c}, long) ? 6 : 7;',
'obj':f'O o; return o.om<{c}>();','fnlocal':f'int q({c}); return (int)sizeof(q(1));','init':f'Hold<{c}> h{{2}}; return (int)h.v;','ret':None,'param':None,'nested':f'return [] {{ return take({c}(1)); }}();','requires':f'return requires {{ requires sizeof({c}) == 8; }} ? 6 : 7;',
'typedef':f'typedef {c} X; X x = 0; return (int)sizeof(x);','for':f'for ({c} i = 0; i < 3; ++i) if (i == 2) return (int)sizeof(i); return 1;','catch':f'try {{ throw 1; }} catch ({c}) {{ return 1; }} catch (int) {{ return 2; }} return 3;','align':f'alignas({c}) char a; return (int)alignof(decltype(a)) + (int)__alignof__(a);','onlyarg':f'using X = C<(ARG), long, char>; return (int)sizeof(typename X::type);'}
P={}
for k,b in B0.items():
  if b: P['out-'+k]=f'template <class... T> int g() {{ return ([] {{ {b} }}() + ...); }}'
P['out-ret']=f'template <class... T> int g() {{ return (([]() -> {c} {{ return 9; }}()) + ...); }}'
P['out-param']=f'template <class... T> int g() {{ return (int(sizeof([]({c} v) {{ return v; }}(1))) + ...); }}'
IN={'fold':f'return (Hold<{c}>::s + ...);','sizeof':f'return (int(sizeof({c})) + ...);','call':f'return cnt2(Hold<{c}>(1)...);','list':f'return L<{c}...>::n;','init':f'int a[] = {{Hold<{c}>::s...}}; return a[0] + a[1];','bv':'return (bv<(ARG)> + ...);','is':'return Is_<bv<(ARG)>...>::n;','base':f'struct Q : P<T, {c}>... {{}}; return (int)sizeof(Q);','stmt':f'int r = 0; ((r += Hold<{c}>::s), ...); return r;','using':f'using X = L<{c}...>; return X::n;','nested':f'return [] {{ return (Hold<{c}>::s + ...); }}();','generic':f'return [](auto z) {{ return (Hold<{c}>::s + ... + z); }}(1);'}
IN['generic']=f'return [](auto z) {{ return (Hold<{c}>::s + ...) + z; }}(1);'
for k,b in IN.items(): P['in-'+k]=f'template <class T, class U> int cnt2(T a, U b) {{ return sizeof(a) * 2 + sizeof(b); }} template <class... T> int g() {{ return [] {{ {b} }}(); }}'
n = write(out + '/l1', P, OPS)
# local classes, nested and generic lambdas; `pl` is an operand without an alias
B={
'mem':'struct L { int f() { return (ARG) ? 6 : 7; } }; return L{}.f();',
'memcf':'struct L { int f() { return cf<(ARG)>() ? 6 : 7; } }; return L{}.f();',
'memalias':f'struct L {{ int f() {{ return (int)sizeof({c}); }} }}; return L{{}}.f();',
'memstatic':'struct L { static int f() { cf<(ARG)>(); return (ARG) + 3; } }; return L::f();',
'memlate':'struct L { int f() { return h(); } int h() { return cf<(ARG)>() ? 6 : 7; } }; return L{}.f();',
'nested':'return [] { return cf<(ARG)>() ? 6 : 7; }();',
'nested2':'return [] { return [] { cf<(ARG)>(); return 5; }(); }();',
'nestedmem':'return [] { struct L { int f() { return cf<(ARG)>() ? 6 : 7; } }; return L{}.f(); }();',
'memlambda':'struct L { int f() { return [] { return cf<(ARG)>() ? 6 : 7; }(); } }; return L{}.f();',
'dmi':'struct L { int m = (ARG) ? 6 : 7; }; return L{}.m;','dmicf':'struct L { int m = cf<(ARG)>() ? 6 : 7; }; L l; return l.m;',
'scm':'struct L { static constexpr int m() { return (ARG) ? 6 : 7; } int k = m(); }; return L{}.k;',
'ctor':'struct L { int k; L() : k(cf<(ARG)>() ? 6 : 7) {} }; return L().k;','ctorbody':'struct L { int k; L() { k = cf<(ARG)>() ? 6 : 7; } }; return L().k;',
'conv':'struct L { operator int() { return cf<(ARG)>() ? 6 : 7; } }; return L();','op':'struct L { int operator()() { return cf<(ARG)>() ? 6 : 7; } }; return L()();',
'dflt':'struct L { int f(int a = cf<(ARG)>() ? 6 : 7) { return a; } }; return L().f();','noex':'struct L { void f() noexcept(ARG) {} }; return noexcept(L().f()) ? 6 : 7;',
'genlam':'return [](auto z) { return (cf<(ARG)>() ? 6 : 7) + z; }(1);','genlam2':'return [](auto z) { struct L { int f() { return cf<(ARG)>() ? 6 : 7; } }; return L{}.f() + (int)sizeof(z); }(1);',
'genlam3':'return [](auto z) { return [=] { return (cf<(ARG)>() ? 6 : 7) + z; }(); }(1);','auto':'struct L { auto f() { return cf<(ARG)>() ? 6 : 7; } }; return L{}.f();',
'enum':'enum { E = (ARG) ? 6 : 7 }; return E;','static':'static int s = cf<(ARG)>() ? 6 : 7; return s;','ret':'return cf<(ARG)>() ? 6 : 7;','stmt':'cf<(ARG)>(); return 3;'}
OPS={'pl':'sizeof(T) == 4','tr':OPS['tr'],'sz':OPS['sz'],'cf':OPS['cf']}
P={}
for k,b in B.items():
  P['fn-'+k]=f'template <class... T> int g() {{ return ([] {{ {b} }}() + ...); }}'
  P['gen-'+k]=f'template <class... Q> int g() {{ return []<class... T>(T *...) {{ return ([] {{ {b} }}() + ...); }}((Q *)0 ...); }}'
  P['tw-'+k]=f'template <class Z> struct Tw {{ template <class... T> static int g() {{ return ([] {{ {b} }}() + ...); }} }}; template <class A, class B> int g() {{ return Tw<int>::template g<A, B>(); }}'
  P['lst-'+k]=f'int sum(int a, int b) {{ return a + b; }} template <class... T> int g() {{ return sum([] {{ {b} }}()...); }}'
print(n, write(out + '/l2', P, OPS))
