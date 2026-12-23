// WP-4405, [dcl.enum], [expr.prim.lambda.closure], [temp.local], [temp.constr]:
// enum closure numbering and injected names used as template template arguments.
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

template<class, template<class> class> concept Rel = true;
template<class T> struct D {
  template<Rel<D> U> static void constrained(U) {}
  static Rel<D> auto placeholder() { return 1; }
  template<class U> static auto trailing(U) -> decltype((void)Okay<D>, U()) { return {}; }
  template<class U> static auto trailing_mixed(U) -> decltype((void)Rel<D, D>, U()) { return {}; }
};
template void D<int>::constrained(int);
template int D<int>::trailing(int);
template int D<int>::trailing_mixed(int);
int call_placeholder() { return D<int>::placeholder(); }

template<class T> struct Q {
  template<class U> struct N {
    template<class V> static int h(V) requires Okay<N> && Okay<Q> { return 1; }
    template<class V> static int outer_first(V) requires Okay<Q> && Okay<N> { return 2; }
    template<class V> static int mixed(V) requires Rel<V, Q> && Okay<N> { return 3; }
  };
};
template int Q<int>::N<int>::h(int);
template int Q<int>::N<int>::outer_first(int);
template int Q<int>::N<int>::mixed(int);

int init();
template<class T> struct Reg { static int x; };
template<class T> int Reg<T>::x = init();
template<class T> struct S {
  enum class E { e3 = (&Reg<decltype([] {})>::x != nullptr) };
};
int scoped_owner() { return static_cast<int>(S<int>::E::e3); }

template<class T> struct Count {
  enum class E { n = [] { return 1; }() };
  int seed = [] { return init(); }();
};
static_assert(static_cast<int>(Count<int>::E::n) == 1);
template struct Count<int>;
Count<int> count;

// Scoped enums inside local classes keep the class as the lambda's owner.
template<class T> int local_function() {
  struct Local { enum class E { e = (&Reg<decltype([] {})>::x != nullptr) }; };
  return static_cast<int>(Local::E::e);
}
template int local_function<int>();

template<class T> struct LocalMember {
  static int function() {
    struct Local { enum class E { e = (&Reg<decltype([] {})>::x != nullptr) }; };
    return static_cast<int>(Local::E::e);
  }
};
template int LocalMember<int>::function();

inline constexpr auto local_generic = []<class T>(T) {
  struct Local { enum class E { e = (&Reg<decltype([] {})>::x != nullptr) }; };
  return static_cast<int>(Local::E::e);
};
int call_local_generic() { return local_generic(0); }
