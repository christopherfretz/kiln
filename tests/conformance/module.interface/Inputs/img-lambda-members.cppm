// Static data members of class templates initialized by lambdas that a
// declaration image carries (image-lambda-members-run.cpp, WP-5041).
export module imglm;
export namespace lm {
// Named by the interface only through another member: the initializers
// are instantiated by the importer's own uses.
template <class X> struct V {
  static constexpr int v = [](int x) { return x + (int)sizeof(X); }(3);
  static constexpr int (*fp)(int) = [](int x) { return x * 2; };
  static constexpr int touch = 1;
};
// A non-constant inline member the interface odr-uses.
template <class X> struct Z {
  static inline int z = [](int x) { return x + 4; }(1);
};
// A pattern the interface never instantiates.
template <class X> struct P {
  static constexpr auto lam = [](auto x) { return (int)x + (int)sizeof(X); };
  template <class Y> static constexpr auto vl = [](Y y) { return (int)y; };
};
// Not a template.
struct S {
  static constexpr auto lam = [](auto x) { return (int)x * 3; };
  using L = decltype(lam);
};
// A section initializer of placeholder type.
template <class X> struct K {
  static constexpr auto k = sizeof(X) + 1;
  using T = decltype(k);
};
inline int module_use() {
  typename K<int>::T kk = K<int>::k;
  return V<int>::touch + Z<int>::z + S::lam(1) + (int)kk;
}
} // namespace lm
