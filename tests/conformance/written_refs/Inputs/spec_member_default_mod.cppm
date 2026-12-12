export module smd;
template <class X> int m(X) { return 0; }
template <class X> int m(X, X) { return 1; }
export template <class X> struct G {
  static int g(int q = 0) { return q; }
  static int o(int (*q)(X) = m<X>) { return q(X()); }
  G(int q = sizeof(X)) : v(q) {}
  int operator()(int q = 2) const { return q; }
  template <class U> static int h(U u, int q = sizeof(X)) { return q + (int)u; }
  static int d(int q = 7);
  struct N { static int n(int q = 0) { return q; } int w; };
  int v;
  static constexpr int touch = 0;
};
template <class X> int G<X>::d(int q) { return q; }
export inline int module_use() { return G<int>::touch + (int)sizeof(G<int>::N); }
