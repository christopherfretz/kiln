export module lmm;
export template <class X> struct G {
  static constexpr auto lam = [](auto x) { return (int)x + (int)sizeof(X); };
  using L = decltype(lam);
  static constexpr auto v = [](int x) { return x + (int)sizeof(X); }(3);
  static constexpr int touch = 0;
};
export inline int module_use() { return G<int>::touch; }
