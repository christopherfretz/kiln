// [dcl.init.list]/3.6, /3.7, /3.10: inside a template, `{{q}}` for a
// `std::initializer_list<const int *>` is one element made from `{q}`, and `{{i}}` for a
// `const C<int> &` member calls a converting constructor. Neither is a reference bound to a
// scalar's temporary, so neither gets a further pair of braces (WP-6583).
//@ expect: run
//@ std: c++20
//@ stdout: 11 11 11
#include <initializer_list>
extern "C" int printf(const char *, ...);
int one(std::initializer_list<const int *> l) { return l.size() == 1 && *l.begin() != nullptr; }
template <class> int list() { int k = 0; int *q = &k; return one({q}) * 10 + one({{q}}); }
template <class T> struct C { T v; C(T x) : v(x) {} };
template <class T> struct S { const C<T> &r; };
template <class T> int converted() { int i = 1; S<int> s{{i}}; S<int> u{{{i}}}; i = 2; return s.r.v * 10 + u.r.v; }
template <class T> int variable() {
  int i = 1;
  const C<int> &s = {i};
  const C<int> &u = {{i}};
  i = 2;
  return s.v * 10 + u.v;
}
int main() { printf("%d %d %d\n", list<int>(), converted<int>(), variable<int>()); }
