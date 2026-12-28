// [dcl.init.list]/3.10: a variable or reference of dependent type, static or
// not, whose list has only non-dependent elements: in the pattern the list has
// no type and no value (it was evaluated there, an internal error; WP-6441).
//@ expect: run
//@ std: c++20
//@ stdout: 12 12 1 2 1 12
extern "C" int printf(const char *, ...);
struct P { int v; P(int a, int b) : v(a * 10 + b) {} P(const P &o) : v(o.v) {} ~P() {} }; struct L { int a; constexpr L(int x) : a(x) {} };
template <class T> struct G { T p; int n; };
template <class Q> int f() { static const G<Q> &r = {P(1, 2), 1}; return r.p.v; }
template <class Q> int g() { static const G<Q> r = {P(1, 2), 1}; return r.p.v; }
template <class Q> int h() { static constexpr G<Q> r = {L(1), 1}; return r.p.a; }
template <class Q> int k() { constexpr G<Q> r[] = {{L(1), 1}, {2, 3}}; return r[1].p.a; }
template <class Q> const G<Q> &gr = {L(1), 1};
template <class Q> struct S { static inline const G<Q> &m = {P(1, 2), 3}; };
int main() { printf("%d %d %d %d %d %d\n", f<P>(), g<P>(), h<L>(), k<L>(), gr<L>.p.a, S<P>::m.p.v); }
