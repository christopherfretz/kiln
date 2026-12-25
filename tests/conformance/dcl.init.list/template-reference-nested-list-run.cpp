// [dcl.init.list]/3.10, [class.temporary]/6: the temporary a template's
// reference binds from a nested list, with every kind of element: a class
// prvalue of a dependent and of a non-dependent type, a construction that
// names a local, a statement expression and a lambda; aggregates, members of
// class template specializations and arrays; `const T &` and `T &&`.
//@ expect: run
//@ std: c++20
//@ stdout: 1 12 1 12 1 12 12 1 12
//@ stdout: 121 121 121 1232 121 121 | 121 21 2 2 | 2 2 4 121 5 | 2 2 23 | 121 121 0
extern "C" int printf(const char *, ...);
struct Y { int v; }; struct Agg { const Y &r; };
template <class T> int f1() { const Agg(&x)[1] = {Agg{T{1}}}; return x[0].r.v; }
template <class T> int f2() { const Agg(&x)[2] = {Agg{T{1}}, Agg{T{2}}}; return x[0].r.v * 10 + x[1].r.v; }
template <class T> int f3() { Agg(&&x)[1] = {Agg{T{1}}}; return x[0].r.v; }
template <class T> int f4() { Agg(&&x)[2] = {Agg{T{1}}, Agg{T{2}}}; return x[0].r.v * 10 + x[1].r.v; }
template <class T> int f5() { const Agg(&x)[1] = {Agg{Y{1}}}; return x[0].r.v; }
template <class T> int f6() { const Agg(&x)[2] = {Agg{Y{1}}, Agg{Y{2}}}; return x[0].r.v * 10 + x[1].r.v; }
template <class T> int f7() { Agg(&&x)[2] = {Agg{Y{1}}, Agg{Y{2}}}; return x[0].r.v * 10 + x[1].r.v; }
template <class T> int f8() { const Agg(&x)[1] = {{T{1}}}; return x[0].r.v; }
template <class T> int f9() { Agg(&&x)[2] = {{Y{1}}, {T{2}}}; return x[0].r.v * 10 + x[1].r.v; }
int live;
struct P { int v; P(int a, int b) : v(a * 10 + b) { ++live; } P(const P &o) : v(o.v) { ++live; } ~P() { --live; } };
struct C { int v; C(int x) : v(x) {} };
template <class T> struct H { struct A { T p; }; };
template <class Q> int a0() { int g = 1; const H<P>::A &r = {{P(g, 2)}}; g = 9; return r.p.v * 10 + live; }
template <class Q> int a1() { int g = 1; const typename H<Q>::A &r = {{P(g, 2)}}; g = 9; return r.p.v * 10 + live; }
template <class Q> int a2() { int g = 1; H<P>::A &&r = {{P(g, 2)}}; g = 9; return r.p.v * 10 + live; }
template <class Q> int a3() { int g = 1; const P(&r)[2] = {P(g, 2), {g, 3}}; g = 9; return r[0].v * 100 + r[1].v * 10 + live - 100; }
template <class Q> int a4() { int g = 1; P(&&r)[1] = {{g, 2}}; g = 9; return r[0].v * 10 + live; }
template <class Q> int a5() { int g = 1; const H<P>::A(&r)[1] = {{{g, 2}}}; g = 9; return r[0].p.v * 10 + live; }
template <class Q> int b0() { int g = 1; const H<P>::A &r = {{({ int h = g + 1; P(g, h); })}}; g = 9; return r.p.v * 10 + live; }
template <class Q> int b1() { int g = 1; const int(&r)[2] = {({ int h = g + 1; h; }), g}; g = 9; return r[0] * 10 + r[1]; }
template <class Q> int b2() { int g = 1; H<int>::A &&r = {({ Q *q = nullptr; g + 1; })}; g = 9; return r.p; }
template <class Q> int b3() { int g = 1; const long &r = {({ int h = g + 1; h; })}; g = 9; return int(r); }
template <class Q> int l0() { int g = 1; const H<int>::A &r = {[&] { return g + 1; }()}; g = 9; return r.p; }
template <class Q> int l1() { int g = 1; const H<int (*)(int)>::A &r = {[](int x) { return x + 1; }}; return r.p(g); }
template <class Q> int l2() { int g = 1; auto l = [g](int x) { return x + g; }; const typename H<decltype(l)>::A &r = {{l}}; g = 9; return r.p(3); }
template <class Q> int l3() { int g = 1; const P(&r)[1] = {{[g] { return g; }(), [&](auto x) { return x + g; }(1)}}; g = 9; return r[0].v * 10 + live; }
template <class Q> int l4() { int (*const(&r)[1])(int) = {[](int x) { return x + 4; }}; return r[0](1); }
template <class Q> int k0() { const H<C>::A &r = {{2}}; return r.p.v; }
template <class Q> int k1() { const H<C>::A &r = {{C(2)}}; return r.p.v; }
template <class Q> int k2() { const typename H<Q>::A &r = {{2, 3}}; return r.p.v; }
struct Gen { template <class Q> int m(Q) { int g = 1; const H<P>::A &r = {{P(g, 2)}}; g = 9; return r.p.v * 10 + live; } };
int main() {
  printf("%d %d %d %d %d %d %d %d %d\n", f1<Y>(), f2<Y>(), f3<Y>(), f4<Y>(), f5<Y>(), f6<Y>(), f7<Y>(), f8<Y>(), f9<Y>());
  printf("%d %d %d %d %d %d | ", a0<P>(), a1<P>(), a2<P>(), a3<P>(), a4<P>(), a5<P>());
  printf("%d %d %d %d | ", b0<P>(), b1<P>(), b2<P>(), b3<P>());
  printf("%d %d %d %d %d | ", l0<P>(), l1<P>(), l2<P>(), l3<P>(), l4<P>());
  printf("%d %d %d | ", k0<P>(), k1<P>(), k2<P>());
  auto z = [](auto) { int g = 1; P(&&r)[1] = {{g, 2}}; g = 9; return r[0].v * 10 + live; };
  printf("%d %d %d\n", Gen().m(1), z(1), live);
}
