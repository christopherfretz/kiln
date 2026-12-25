// [dcl.init.list]/3.10, [dcl.init.ref]/5.4: a reference initialized from a
// braced list that makes a temporary (an aggregate, an array, a scalar of
// another type) does so when a template is instantiated too: the list
// initializes the temporary again, and the reference extends its lifetime.
//@ expect: run
//@ std: c++14
//@ stdout: 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 | 3 3
extern "C" int printf(const char *, ...);
int live;
struct D { int v; D(int x) : v(x) { ++live; } D(const D &o) : v(o.v) { ++live; } ~D() { --live; } };
struct A { int x, y; };
struct B { A a; int z; };
struct H { D d; int z; };
template <class T> struct Agg { T t; int n; };
struct E { E(int) {} int k = 1; };
struct G { E e; };

template <class P> int constants() { const A &r = {1, 2}; return r.x; }
template <class P> int local() { int i = 1; const A &r = {i, 2}; i = 9; return r.x; }
template <class P> int nested() { int i = 1; const B &r = {{i, 2}, 3}; i = 9; return r.a.x; }
template <class P> int direct() { int i = 1; const A &r{i, 2}; i = 9; return r.x; }
template <class P> int rvalue() { int i = 1; A &&r = {i, 2}; r.x += 0; return r.x; }
template <class P> int array() { int i = 1; const int (&r)[2] = {i, 2}; i = 9; return r[0]; }
template <class P> int element() { A l{1, 2}; const B &r = {{l}, 3}; l.x = 9; return r.a.x; }
template <class P> int scalar() { int i = 1; const long &r = {i}; i = 9; return int(r); }
template <class P> int scalar_direct() { int i = 1; const long &r{i}; i = 9; return int(r); }
template <class P> int alias() { int i = 9; const int &r = {i}; i = 1; return r; }
template <class P> int empty() { const long &r = {}; return int(r) + 1; }
template <int> int value_param() { int c = 1; int(&&a)[1] = {c}; c = 9; return a[0]; }
template <class T> int class_array() { const G(&x)[1] = {G{T{1}}}; return x[0].e.k; }
template <class T> int spec() { int i = 1; const Agg<int> &r = {i, 2}; i = 9; return r.t; }
template <class T> int spec_nested() { int i = 1; const Agg<A> &r = {{i, 2}, 3}; i = 9; return r.t.x; }
template <class T> int spec_array() { A l{1, 2}; const Agg<A>(&r)[1] = {{l, 3}}; l.x = 9; return r[0].t.x; }
template <class T> int dependent() { T i = 1; const Agg<T> &r = {i, 2}; i = 9; return r.t; }
template <class P> int lives() {
  int i = 1;
  const H &r = {{i}, 2};
  int n = live;
  return n == 1 && r.d.v == 1 ? 1 : 0;
}
struct Generic {
  template <class P> int operator()(P) const { int i = 3; const A &r = {i, 2}; i = 9; return r.x; }
};
int main() {
  printf("%d %d %d %d %d %d %d %d %d ", constants<int>(), local<int>(), nested<int>(), direct<int>(),
         rvalue<int>(), array<int>(), element<int>(), scalar<int>(), scalar_direct<int>());
  printf("%d %d %d %d %d %d %d %d %d", alias<int>(), empty<int>(), value_param<0>(), class_array<E>(),
         spec<int>(), spec_nested<int>(), spec_array<int>(), dependent<int>(), lives<int>());
  auto f = [](auto) { int i = 3; const A &r = {i, 2}; i = 9; return r.x; };
  printf(" | %d %d\n", f(0), Generic()(0));
  return live;
}
