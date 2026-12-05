// WP-4405: lambdas in enum initializers and injected class names in constraints.
template<template<class> class TT> concept Okay = true;
template<class T> struct Outer {
  enum { e = [] { return 1; }() };
  enum class E { e = [] { return 2; }() };
  using L = decltype([] {});
  static L make() { return {}; }
  template<class U> static int f(U) requires Okay<Outer> { return 1; }
  template<class U> requires Okay<Outer> static int g(U) { return 2; }
  template<class U> requires Okay<::Outer> static int qualified(U) { return 3; }
};
template struct Outer<int>;
template int Outer<int>::f(int);
template int Outer<int>::g(int);
template int Outer<int>::qualified(int);
void use() { Outer<int>::make()(); }
template<class T> struct [[gnu::abi_tag("v1")]] Tagged {
  struct Inner { static constexpr bool flag = true; };
  template<class U> requires Tagged::Inner::flag static int f(U) { return 3; }
  template<class U> requires Okay<Tagged> static int g(U) { return 4; }
};
template int Tagged<int>::f(int);
template int Tagged<int>::g(int);

namespace Nested {
template<class T> struct C {
  template<class U> struct In {
    template<class V> requires Okay<In> static int a(V) { return 1; }
    template<class V> requires Okay<C> static int b(V) { return 1; }
  };
};
template int C<int>::In<int>::a(int);
template int C<int>::In<int>::b(int);
}

template<class T> struct Scoped {
  enum class E { first = [] { return 2; }(), second = [](int n) { return n; }(3) };
  static constexpr int force = (int)E::second;
  using L = decltype([] {});
  using M = decltype([](int) {});
  static L make() { return {}; }
  static M make_other() { return {}; }
};
static_assert(Scoped<int>::force == 3);
void scoped() { Scoped<int>::make()(); Scoped<int>::make_other()(0); }

inline int local() {
  enum class E { n = [] { return 4; }() };
  return [](int n) { return n; }((int)E::n);
}
int use_local() { return local(); }
