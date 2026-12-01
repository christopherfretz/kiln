// [namespace.udecl]/1, [temp.dep.type]/6: a using-declarator with a
// dependent qualifier (`using T::f;`) beside member templates `f` of the
// class template: the template-id `f<int>(...)`, unqualified or as
// `D::f<int>(...)`, names the instantiated class's overload set, which holds
// both the base's member templates the declarator names and the class's own
// (clang 19/22 and GCC accept). Reduced from GCC g++.dg/cpp0x/pr87750.C and
// g++.dg/lookup/pr87531-2.C. WP-3846.
//@ expect: run
//@ strict-diags
//@ stdout: 1 2 3 4 5 6
#include <cstdio>
struct Base {
  template <class T> int f(T) { return 1; }
};
template <class T> struct Two : T {
  using T::f;
  template <class U> int f() { return 2; }
  int a() { return f<int>(1); }
  int b() { return f<int>(); }
  int c() { return Two::f<int>(1) + 2; }
  int d() { return Two::f<int>() + 2; }
  int e() { return Two::template f<int>(1) + 4; }
  int g() { return this->template f<int>() + 4; }
};
int main() {
  Two<Base> t;
  std::printf("%d %d %d %d %d %d\n", t.a(), t.b(), t.c(), t.d(), t.e(), t.g());
}
