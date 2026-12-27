#!/usr/bin/env python3
"""The 47 operands of the table in forms47.md: each as the argument of an alias in a member template with its own pack (WP-5845, WP-6382).
forms47.py <out folder>   writes <out>/<form>.cpp. A program returns the size of the parameter (8 or 1);
the symbol of `g` (nm, the name with `1gI`) shows whether the argument is a value or an expression."""
import os, sys
PRE='''template <class...> using V = void;
template <class U, class...> using F = U;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct P { int a; int b; };
struct Fl { float f; };
constexpr unsigned long kk = 8;
static const unsigned long sk = 8;
inline constexpr unsigned long ik = 8;
constexpr unsigned long arr[] = {4, 8};
constexpr int *np = nullptr;
enum E { e8 = 8 };
enum class S : unsigned long { s8 = 8 };
template <class T> struct X1 { static constexpr unsigned long value = 8; };
template <class T> constexpr unsigned long vt = 8;
struct M { unsigned long n; constexpr unsigned long get() const { return n; } constexpr operator unsigned long() const { return n; } static constexpr unsigned long st() { return 8; } static constexpr unsigned long sm = 8; constexpr unsigned long operator()() const { return n; } constexpr unsigned long operator[](int) const { return n; } constexpr unsigned long operator+(int i) const { return n + i; } };
constexpr M m8{8};
constexpr const M *pm = &m8;
struct Lit { int v; constexpr Lit(int i) : v(i) {} };
constexpr unsigned long fd(unsigned long n = 8) { return n; }
constexpr unsigned long fp(unsigned long n) { return n; }
template <class T> constexpr unsigned long ft(T n) { return n; }
template <unsigned long N> constexpr unsigned long fn() { return N; }
constexpr unsigned long operator""_u(unsigned long long n) { return n; }
constexpr bool operator==(unsigned long a, Lit b) { return a == (unsigned long)b.v; }
template <class T> concept Big = sizeof(T) >= 4;
template <class...> struct Ls {};
int gl;
'''
D='V<decltype(T::x)>'
Z=f'sizeof({D} *)'
O={}
Q=f'({Z} == 8)'
for n,e in [('tmpl-call',f'ft({Q})'),('member-call-arg',f'mf.g({Q})'),('static-tmpl-call',f'Mf::h({Q})'),('operator',f'{Z} == Lit(8)'),('subscript',f'arr[{Q}] == 8'),('subscript-plain',f'"ab"[{Z} - 8] == 97'),('lambda-arg',f'[](bool b) {{ return b; }}({Q})'),('lambda-in',f'[] {{ return {Q}; }}()'),('const-cast',f'const_cast<const bool &>((const bool &){Q})'),('reinterpret',f'reinterpret_cast<V<decltype(T::x)> *>(0) == nullptr'),('requires',f'requires {{ requires {Q}; }}'),('concept',f'Big<F<int, decltype(T::x)>>'),('builtin-call',f'__builtin_expect({Q}, 1)'),('constant-p',f'__builtin_constant_p({Q})'),('choose-cond',f'__builtin_choose_expr({Q}, true, false)'),('choose-arm',f'__builtin_choose_expr(true, {Q}, false)'),('generic-ctrl',f'_Generic((F<int, decltype(T::x)>)0, int: true, default: false)'),('generic-arm',f'_Generic(0, int: {Q}, default: false)'),('offsetof',f'__builtin_offsetof(F<P, decltype(T::x)>, b) == 4'),('bit-cast',f'__builtin_bit_cast(bool, {Q})'),('bit-cast-type',f'__builtin_bit_cast(F<bool, decltype(T::x)>, true)'),('compound',f'sizeof((int[]){{{Q}, 1}}) == 8'),('compound-type',f'(F<int, decltype(T::x)>){{1}} == 1'),('class-init',f'Mf{{{Q}}}.b'),('member-of',f'(F<Mf, decltype(T::x)>){{true}}.b'),('ptr-arith',f'"ab" + {Z} != nullptr'),('comma',f'({Q}, true)'),('var-template',f'vt<F<int, decltype(T::x)>> == 8'),('var-template-val',f'bv<{Q}>'),('class-member',f'X1<F<int, decltype(T::x)>>::value == 8'),('class-member-val',f'bs<{Q}>::value'),('static-tid',f'fn<{Z}>() == 8'),('types-compat',f'__builtin_types_compatible_p(F<int, decltype(T::x)>, int)'),('trait-int',f'__is_same(F<int, decltype(T::x)>, int)'),('lvalue-expr',f'__is_lvalue_expr(arr[{Q}])'),('rvalue-expr',f'__is_rvalue_expr({Q})'),('string-size',f'sizeof("ab") + {Z} == 11'),('noexcept-call',f'noexcept(fp({Z})) || true'),('plain-call',f'fp({Z}) == 8'),('int128',f'(__int128){Z} == 8'),('float',f'{Z} == 8.0'),('new',f'noexcept(new char[{Z}]) || true'),('throw',f'noexcept(throw {Z}) == false'),('typeid',f'sizeof(Ls<F<int, decltype(T::x)>>) == 1'),('alignof',f'alignof(F<int, decltype(T::x)>) == 4'),('array-rank',f'__array_rank(F<int[2], decltype(T::x)>) == 1'),('sizeof-pack',f'sizeof...(T) == 1')]: O[n]=e
PRE+='''struct Mf { bool b; constexpr bool g(bool x) const { return x; } template <class Z> static constexpr bool h(Z z) { return z; } };
constexpr Mf mf{true}; template <bool B> constexpr bool bv = B; template <bool B> struct bs { static constexpr bool value = B; };
'''
N='template <class... T> struct O {\n  template <class... U> static int g(Ct<(@), U, char>... v) { return (int(sizeof(v)) + ... + 0); }\n};\nint main() { return O<A>::g<long>(1); }\n'
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
for k, e in O.items():
    with open(f'{out}/{k}.cpp', 'w') as f: f.write(PRE + N.replace('@', str(e)))
print(len(O))
