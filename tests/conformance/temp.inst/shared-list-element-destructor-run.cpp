//@ expect: run
//@ std: c++20
// WP-5674, WP-5981: [dcl.init.aggr]/8: aggregate initialization potentially
// invokes the destructor of each element of class type, also in an expression
// of a template that does not depend on its parameters: the destructor, of a
// class template, was an undefined symbol for a `std::initializer_list`.
#include <initializer_list>
int live;
template<class T> struct C {
  T a;
  C(T x) : a(x) { ++live; }
  C(const C &o) : a(o.a) { ++live; }
  ~C() { --live; }
};
template<class T> struct Listed { int n; Listed(std::initializer_list<C<T>> l) : n(static_cast<int>(l.size())) {} };
struct Aggregate { C<char> a; int n; };
struct Based : C<short> { int n; };
int g = 1;
unsigned u = 1;
int size(std::initializer_list<C<int>> l) { return static_cast<int>(l.size()) + live; }
template<class T> int call() { return size({g, g}); }
template<class T> int constructed() { return Listed<long>{1L, 2L, 3L}.n; }
template<class T> int parenthesized() { return Listed<unsigned>({u, u, u}).n; }
template<class T> int aggregate() { return Aggregate{'a', g}.n + Aggregate{.a = 'b', .n = g}.n; }
template<class T> int based() { return Based{static_cast<short>(1), g}.n; }
template<class T> int array() { auto *p = new C<double>[2]{1.0, 2.0}; int r = live; delete[] p; return r; }
template<class T> struct D {
  T a;
  D(T x) : a(x) { ++live; }
  D(const D &o) : a(o.a) { ++live; }
  ~D() { --live; }
};
struct Paren { D<char> a; int n; };
struct ParenBased : D<short> { int n; };
template<class T> int with_new() {
  auto *p = new Paren('a', 1);
  auto *q = new ParenBased(D<short>(1), 2);
  int r = live + p->n + q->n;
  delete p;
  delete q;
  return r;
}
int positive(int n) { return n > 0 ? n : throw n; }
struct Kept { D<long> a; int n; };
template<class T> int thrown() { return (new Kept(1L, positive(live)))->n; }
int caught() {
  try { return thrown<int>(); } catch (int n) { return n; }
}
int main() {
  if (with_new<int>() != 5) return 3;
  live = -1;
  if (caught() != 0 || live != -1) return 4;
  live = 0;
  if (call<int>() != 4 || constructed<int>() != 3 || parenthesized<int>() != 3) return 1;
  if (aggregate<int>() != 2 || based<int>() != 1 || array<int>() != 2) return 2;
  return live;
}
