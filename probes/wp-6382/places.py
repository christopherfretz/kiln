#!/usr/bin/env python3
"""Pack places: 60 places of a pack pattern x 27 operands = 1,620 programs (WP-5845, WP-6382).
places.py <out folder>   writes 1,140 programs to <out>/p1 and 480 to <out>/p2, named <place>.<operand>.cpp.
The value a program returns is the answer; compare it with clang's."""
import os, sys
D='V<decltype(T::x)>'; TR=f'__is_same({D}, void)'; SZ=f'(sizeof({D} *) == 8)'
OPS1={'tr':TR,'nottr':f'!__is_same({D}, int)','sz':SZ,'and':f'{SZ} && {TR}','false':f'__is_same({D}, int)','arr':f'sizeof(char[{TR} + 1]) == 2',
 'cf':f'cf<{TR}>()','cfsz':f'cf<{SZ}>()','fb':f'sizeof(fb<{TR}>(0)) == 8','fbsz':f'sizeof(fb<{SZ}>(0)) == 8','fl':f'sizeof(fl<{TR}>(0)) == 8','fcp':f'sizeof(fcp<{TR}>(0)) == 8',
 'bov':f'Bo<{TR}>::v','bof':f'Bo<{TR}>::f()','bosz':f'Bo<{SZ}>::v','ftct':f'sizeof(ft<Ct<{SZ}, long, char>>(0)) == 8','cho':f'__builtin_choose_expr({TR}, 1, 0) == 1','cst':f'static_cast<bool>({TR})','val':f'{TR} && sizeof(T) == 4'}
PRE='''template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; }; struct A2 { int x; }; struct N {};
template <class T> struct Hold { T v = 1; constexpr Hold(int i) : v(i) {} Hold() = default; static constexpr int s = sizeof(T) + 1; int m() { return sizeof(T) + 2; }
  static int sm() { return sizeof(T) + 3; } template <class U> int mt() { return sizeof(T) + sizeof(U); } template <class U> static int smt() { return sizeof(T) + 2 * sizeof(U); } template <class U> static constexpr int sv = sizeof(U) + 5; };
template <class T> int ov(T) { return sizeof(T); }
template <bool B> Ct<B, long, char> fb(int); template <bool B> long fl(int); template <bool B> C<B, long, char> *fcp(int); template <class T> T ft(int);
template <bool B> constexpr bool cf() { return B; } template <bool B> struct Bo { static constexpr bool v = B; static constexpr bool f() { return B; } };
template <class...> struct L { static constexpr int n = 1; }; template <class X, class... Y> struct L<X, Y...> { static constexpr int n = sizeof(X) + 2 * L<Y...>::n; };
template <class, class> struct P { static constexpr int v = 1; }; template <class T> constexpr int cnt() { return sizeof(T); } template <class T> constexpr int vt = sizeof(T) + 7;
template <int... Is> struct Is_ { static constexpr int n = (Is + ... + 0); }; struct O { template <class U> int om() { return sizeof(U); } template <class U> static int os() { return sizeof(U) + 1; } };
template <class T, class U> struct Two { T a; U b; };
'''
PRE2=PRE+'''struct M { template <bool B> Ct<B, long, char> fb(int); template <bool B> long fl(int); template <bool B> static Ct<B, long, char> sfb(int); template <bool B> constexpr bool cf() const { return B; } template <bool B> static constexpr bool scf() { return B; } };
template <bool B> Ct<B, long, char> fov(int); template <bool B> int fov(const char *); template <bool B> long fpp(Ct<B, int, char *>);
'''
OPS={'mfb':f'sizeof(M().fb<{TR}>(0)) == 8','mfl':f'sizeof(M().fl<{TR}>(0)) == 8','msfb':f'sizeof(M::sfb<{TR}>(0)) == 8','mcf':f'M().cf<{TR}>()','mscf':f'M::scf<{TR}>()','fov':f'sizeof(fov<{TR}>(0)) == 8','fpp':f'sizeof(fpp<{TR}>(0)) == 8','qfb':f'sizeof(::fb<{TR}>(0)) == 8'}
# place : (declarations, expression)
c='Ct<(ARG), long, char>'; h=f'Hold<{c}>'
PL={ # place : (declarations, expression)
'base':(f'template <class... T> struct S : {h}... {{}};','sizeof(S<A>)'),
'meminit':(f'template <class... T> struct S : {h}... {{ S() : {h}(3)... {{}} }};','sizeof(S<A>)'),
'mem-data':(f'template <class... T> struct S : {h}... {{ int g() {{ return (ov({h}::v) + ...); }} }};','S<A>().g()'),
'mem-fn':(f'template <class... T> struct S : {h}... {{ int g() {{ return ({h}::m() + ...); }} }};','S<A>().g()'),
'mem-this':(f'template <class... T> struct S : {h}... {{ int g() {{ return (this->{h}::m() + ...); }} }};','S<A>().g()'),
'mem-thisdata':(f'template <class... T> struct S : {h}... {{ int g() {{ return (ov(this->{h}::v) + ...); }} }};','S<A>().g()'),
'mem-tmpl':(f'template <class... T> struct S : {h}... {{ int g() {{ return ({h}::template mt<short>() + ...); }} }};','S<A>().g()'),
'mem-tmplarg':(f'template <class... T> struct S : O {{ int g() {{ return (this->om<{c}>() + ...); }} }};','S<A, A2>().g()'),
'mem-tmplimpl':(f'template <class... T> struct S : O {{ int g() {{ return (om<{c}>() + ...); }} }};','S<A, A2>().g()'),
'mem-obj':(f'template <class... T> int g() {{ O o; return (o.om<{c}>() + ...); }}','g<A, A2>()'),
'mem-objstatic':(f'template <class... T> int g() {{ O o; return (o.os<{c}>() + ...); }}','g<A, A2>()'),
'mem-objq':(f'template <class... T> int g() {{ Hold<long> o(1); Hold<long> *p = &o; return (p->{h}::m() + ...); }}','g<A, A2>()'),
'mem-addr':(f'template <class... T> int g() {{ Hold<long> o(1); return ((o.*(&{h}::m))() + ...); }}','g<A, A2>()'),
'mem-smt':(f'template <class... T> int g() {{ return (Hold<int>::smt<{c}>() + ...); }}','g<A, A2>()'),
'static-data':(f'template <class... T> int g() {{ return ({h}::s + ...); }}','g<A, A2>()'),
'static-fn':(f'template <class... T> int g() {{ return ({h}::sm() + ...); }}','g<A, A2>()'),
'static-var':(f'template <class... T> int g() {{ return (Hold<int>::sv<{c}> + ...); }}','g<A, A2>()'),
'var-tmpl':(f'template <class... T> int g() {{ return (vt<{c}> + ...); }}','g<A, A2>()'),
'fn-tmpl':(f'template <class... T> int g() {{ return (cnt<{c}>() + ...); }}','g<A, A2>()'),
'fn-addr':(f'template <class... T> int g() {{ int (*p[])() = {{&cnt<{c}>...}}; int r = 0; for (auto q : p) r += q(); return r; }}','g<A, A2>()'),
'partial':(f'template <class... T> struct P<L<T...>, L<{c}...>> {{ static constexpr int v = 2; }};','P<L<A, A2>, L<long, long>>::v * 10 + P<L<N>, L<long>>::v'),
'partial-char':(f'template <class... T> struct P<L<T...>, L<{c}...>> {{ static constexpr int v = 2; }};','P<L<A, A2>, L<char, char>>::v * 10 + P<L<N>, L<char>>::v'),
'partial-hold':(f'template <class... T> struct P<L<T...>, L<{h}...>> {{ static constexpr int v = 2; }};','P<L<A, A2>, L<Hold<long>, Hold<long>>>::v * 10 + P<L<N>, L<Hold<long>>>::v'),
'partial-base':(f'template <class T> struct Q {{ int g() {{ return 1; }} }}; template <class... T> struct Q<L<T...>> : {h}... {{ int g() {{ return ({h}::m() + ...); }} }};','Q<L<A>>().g() * 3 + sizeof(Q<L<A>>)'),
'partial-var':(f'template <class, class> constexpr int pv = 1; template <class... T> constexpr int pv<L<T...>, L<{c}...>> = 2;','pv<L<A, A2>, L<long, long>> * 10 + pv<L<N>, L<long>>'),
'using':(f'template <class... T> struct S : {h}... {{ using {h}::m...; }};','S<A>().m()'),
'using-ctor':(f'template <class... T> struct S : {h}... {{ using {h}::Hold...; }};','sizeof(S<A>(3))'),
'targs':(f'template <class... T> int g() {{ return L<{c}...>::n; }}','g<A, A2>()'),
'targs-alias':(f'template <class... X> using La = L<X...>; template <class... T> int g() {{ return La<{c}...>::n; }}','g<A, A2>()'),
'targs-nontype':(f'template <class... T> int g() {{ return Is_<sizeof({c})...>::n; }}','g<A, A2>()'),
'targs-memval':(f'template <class... T> int g() {{ return Is_<{h}::s...>::n; }}','g<A, A2>()'),
'targs-fn':(f'template <class... X> constexpr int k() {{ return L<X...>::n; }} template <class... T> int g() {{ return k<{c}...>(); }}','g<A, A2>()'),
'sizeofpack':(f'template <class... X> constexpr int k() {{ return sizeof...(X) * 10 + L<X...>::n; }} template <class... T> int g() {{ return k<{c}...>() + sizeof...(T); }}','g<A, A2>()'),
'alignas':(f'template <class... T> struct S {{ alignas({c}...) char ch; }};','alignof(S<A, A2>)'),
'alignas-expr':(f'template <class... T> struct S {{ alignas((sizeof({c}))...) char ch; }};','alignof(S<A, A2>)'),
'capture-init':(f'template <class... T> int g() {{ return [...y = {c}(1)] {{ return (sizeof(y) + ...); }}(); }}','g<A, A2>()'),
'capture-mem':(f'template <class... T> int g() {{ return [...y = {h}(2).m()] {{ return (y + ...); }}(); }}','g<A, A2>()'),
'lambda-body':(f'template <class... T> int g() {{ return ([] {{ return {h}::s; }}() + ...); }}','g<A, A2>()'),
'lambda-inside':(f'template <class... T> int g() {{ return [] {{ return ({h}::s + ...); }}(); }}','g<A, A2>()'),
'lambda-param':(f'template <class... T> int g() {{ return [](auto... a) {{ return (sizeof(a) + ...); }}({c}(1)...); }}','g<A, A2>()'),
'noexcept-type':(f'template <class... T> int g({c}...) noexcept((({h}::s == 9) && ...)); ','noexcept(g<A, A2>(1, 1)) + 3'),
'noexcept-size':(f'template <class... T> void g() noexcept(((sizeof({c}) == 8) && ...)); ','noexcept(g<A, A2>()) + 3'),
'param':(f'template <class... T> int g({c}... v) {{ return (sizeof(v) + ...); }}','g<A, A2>(1, 1)'),
'param-hold':(f'template <class... T> int g({h}... v) {{ return (v.m() + ...); }}','g<A, A2>(1, 1)'),
'param-fnptr':(f'template <class... T> int g({c} (*...v)()) {{ return (sizeof(v()) + ...); }}','g<A, A2>(0, 0)'),
'ret':(f'template <class... T> L<{c}...> g(); ','decltype(g<A, A2>())::n'),
'bound':(f'template <class... T> int g() {{ int a[] = {{int(sizeof({c}))...}}; int r = 0; for (int i : a) r += i; return r; }}','g<A, A2>()'),
'init-list':(f'template <class... T> int g() {{ Hold<long> a[] = {{Hold<long>({h}(2).m())...}}; int r = 0; for (auto &i : a) r += i.v; return r; }}','g<A, A2>()'),
'new':(f'template <class... T> int g() {{ return (sizeof(*new {c}(1)) + ...); }}','g<A, A2>()'),
'typeid-size':(f'template <class... T> int g() {{ return (int(sizeof({h}) + alignof({c})) + ...); }}','g<A, A2>()'),
'dtor':(f'template <class... T> int g() {{ {h[:0]}long l = 1; ((&l)->~{c}(), ...); return 3; }}'.replace('->~','->~') if 0 else 'template <class X> int de(X *) { return sizeof(X); } '+f'template <class... T> int g() {{ return (de(({c} *)0) + ...); }}','g<A, A2>()'),
'requires':(f'template <class... T> requires ((sizeof({c}) == 8) && ...) int g() {{ return 1; }} template <class... T> int g() {{ return 2; }}','g<A, A2>()'),
'requires-mem':(f'template <class... T> requires (({h}::s == 9) && ...) int g() {{ return 1; }} template <class... T> int g() {{ return 2; }}','g<A, A2>()'),
'requires-expr':(f'template <class... T> int g() {{ return (requires({h} q) {{ q.m(); }} + ...); }}','g<A, A2>()'),
'default-targ':(f'template <class... T> struct S {{ template <class U = L<{c}...>> static int k() {{ return U::n; }} }};','S<A, A2>::k()'),
'ttp':(f'template <template <class...> class TT, class... T> int g() {{ return TT<{c}...>::n; }}','g<L, A, A2>()'),
'friend':(f'template <class... T> struct S {{ friend int fr(S *, {c}... v) {{ return (sizeof(v) + ... + 0); }} }};','fr((S<A, A2> *)0, 1, 1)'),
'deduce':(f'template <class... T> int g(L<T...> *, L<{c}...> *) {{ return 1; }} int g(...) {{ return 2; }}','g((L<A, A2> *)0, (L<long, long> *)0) * 10 + g((L<N> *)0, (L<long> *)0)'),
'nested':(f'template <class... T> struct S {{ template <class... U> static int k() {{ return (int(sizeof(Two<{c}, U>)) + ...); }} }};','S<A, A2>::template k<char, long>()'),
'ooc':(f'template <class... T> struct S {{ int g({c}...); }}; template <class... T> int S<T...>::g({c}...) {{ return sizeof...(T); }}','S<A, A2>().g(1, 1)'),
}
def write(folder, pre, ops):
    os.makedirs(folder, exist_ok=True)
    for p, (d, e) in PL.items():
        for k, a in ops.items():
            with open(f'{folder}/{p}.{k}.cpp', 'w') as f: f.write(pre + d.replace('ARG', a) + f'\nint main() {{ return {e}; }}\n')
    return len(PL) * len(ops)
if __name__ == '__main__':
    out = sys.argv[1]; print(write(out + '/p1', PRE, OPS1), write(out + '/p2', PRE2, OPS))
