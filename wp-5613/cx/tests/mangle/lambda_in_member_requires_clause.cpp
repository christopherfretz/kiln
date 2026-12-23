// Mangling differential (WP-4350): a lambda in a member function's
// requires-clause (or static_assert) inside a dependent class context is
// numbered in that class (`UlvE_`, `UlvE0_`, ...), matching clang 19 and 22,
// while one in a non-template class or at namespace scope keeps `$_N`.
struct S {
  template <class T> void f(T) requires ([] { return true; }()) {}
  template <class T> requires ([] { return true; }()) void g(T) {}
};
template <class T> struct TS {
  static_assert([] { return true; }());
  void f(T) requires ([] { return true; }()) {}
  template <class U> void g(U) requires ([] { return true; }()) {}
  template <class U> requires ([] { return true; }()) void h(U) {}
};
template <class T> struct Out {
  struct In {
    void f() requires ([] { return true; }()) {}
  };
};
template <class T> void nf(T) requires ([] { return true; }()) {}
template <class T> requires ([] { return true; }()) void ng(T) {}
template <class T> struct FT {
  friend void ff(FT) requires ([] { return true; }()) {}
};
void use() {
  S s;
  s.f(1);
  s.g(1);
  TS<int> ts;
  ts.f(1);
  ts.g(1);
  ts.h(1);
  Out<int>::In oi;
  oi.f();
  nf(1);
  ng(1);
  FT<int> ft;
  ff(ft);
}
