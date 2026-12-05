// [expr.prim.lambda.closure], Itanium mangling (WP-4350): a lambda in a
// member function's requires-clause inside a dependent class context gets a
// class mangling number (`UlvE_`), matching clang 19 and 22.
//@ expect: ir
//@ std: c++20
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
template <class T> struct FT {
  friend void ff(FT) requires ([] { return true; }()) {}
};
void use() {
  TS<int> ts;
  ts.f(1);
  ts.g(1);
  ts.h(1);
  Out<int>::In oi;
  oi.f();
  FT<int> ft;
  ff(ft);
}
