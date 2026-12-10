export module smdr;
template <class X> int m(X) { return 1; }
template <class X> int m(X, X) { return 2; }
export template <class X> struct G {
  static int g(int q = 3) { return q; }
  static int o(int (*q)(X) = m<X>) { return q(X()); }
  G(int q = sizeof(X)) : v(q) {}
  int operator()(int q = 5) const { return q; }
  template <class U> static int h(U u, int q = sizeof(X)) { return q + (int)u; }
  static int d(int q = 7);
  struct N { static int n(int q = 11) { return q; } int w; };
  int v;
  static constexpr int touch = 0;
};
template <class X> int G<X>::d(int q) { return q; }
export template <class X> struct B { static int b(int q = 13) { return q; } };
export template <class X> struct D : B<X> { static constexpr int touch = 0; };
export template <class X> struct C { X v; C(X x, int q = 17) : v(x + q) {} };
export C c0(1, 2);
export inline int module_use() {
  return G<int>::touch + (int)sizeof(G<int>::N) + D<int>::touch + c0.v;
}
