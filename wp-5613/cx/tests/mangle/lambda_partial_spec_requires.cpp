// Mangling differential (spec/abi.md §8.15, WP-4383): lambdas in
// requires-clauses (and static_assert numbering) of class-template partial
// specializations, primary class templates, explicit specializations, and
// nested classes / member templates inside them. A lambda inside a dependent
// class context (primary template, partial specialization, or nested class
// therein) gets a mangling number (`UlvE_`), and a partial specialization
// enclosing prefix mangles as `<template-prefix> <template-args>`
// (`NS_IT_iE`), matching clang 19 and 22.

template <class T, class V> struct TS { void f() {} };
template <class T> struct TS<T, int> {
  void f() requires ([] { return true; }()) {}
  static_assert([] { return true; }());
  template <class U> void g(U) requires ([] { return true; }()) {}
  auto k() { return [] { return 1; }(); }
  struct Inner {
    void h() requires ([] { return true; }()) {}
    template <class U> void m(U) requires ([] { return true; }()) {}
  };
};
template <> struct TS<int, long> {
  template <class U> void g(U) requires ([] { return true; }()) {}
  static_assert([] { return true; }());
  auto k() { return [] { return 1; }(); }
  struct Inner {
    template <class U> void m(U) requires ([] { return true; }()) {}
  };
};

// Primary class template with requires-clause lambdas and nested class.
template <class T, class V> struct Prim {
  void f() requires ([] { return true; }()) {}
  template <class U> void g(U) requires ([] { return true; }()) {}
  struct Inner {
    void h() requires ([] { return true; }()) {}
  };
};

// Multiple lambdas in one requires-clause (partial-spec prefix substitution).
template <class T, class V> struct Two {};
template <class T> struct Two<T, int> {
  void f() requires ([] { return true; }() && [] { return true; }()) {}
  template <class U> void g(U) requires ([] { return true; }() && [] { return true; }()) {}
};

// Partial specializations with packs, NTTPs, namespaces, and member templates.
using I = int;
template <class T> struct Box {};
template <class... Ts> struct Pack {};
template <class T, class... Rest> struct Pack<T, I, Rest...> {
  void f() requires ([] { return true; }()) {}
  template <class U> void g(U) requires ([] { return true; }()) {}
};
template <int A, int B> struct Nttp {};
template <int N> struct Nttp<N, 1> {
  void f() requires ([] { return true; }()) {}
  template <class U> void g(U) requires ([] { return true; }()) {}
};
namespace ns {
template <class T, class V> struct NS {};
template <class T> struct NS<Box<T>, I> {
  void f() requires ([] { return true; }()) {}
  template <class U> void g(U) requires ([] { return true; }()) {}
};
} // namespace ns
template <class A> struct Out {
  template <class T, class V> struct In {};
  template <class T> struct In<T, int> {
    void f() requires ([] { return true; }()) {}
    template <class U> void g(U) requires ([] { return true; }()) {}
  };
};
template <class T, class V> struct NestedT {};
template <class T> struct NestedT<T, int> {
  template <class W> struct Inner {
    void f() requires ([] { return true; }()) {}
    template <class Z> void g(Z) requires ([] { return true; }()) {}
  };
};

int use() {
  TS<long, int> a;
  a.f();
  a.g(1);
  TS<long, int>::Inner ai;
  ai.h();
  ai.m(1);
  TS<int, long> b;
  b.g(1);
  TS<int, long>::Inner bi;
  bi.m(1);
  Prim<double, double> p;
  p.f();
  p.g(1);
  Prim<double, double>::Inner pi;
  pi.h();
  Two<long, int> tw;
  tw.f();
  tw.g(1);
  Pack<long, int, char, short> pk;
  pk.f();
  pk.g(1);
  Nttp<5, 1> nt;
  nt.f();
  nt.g(1);
  ns::NS<Box<long>, int> s;
  s.f();
  s.g(1);
  Out<double>::In<long, int> oi;
  oi.f();
  oi.g(1);
  NestedT<long, int>::Inner<double> ni;
  ni.f();
  ni.g(1);
  return a.k() + b.k();
}
