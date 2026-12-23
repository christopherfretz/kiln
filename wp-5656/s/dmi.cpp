struct Res { int n; Res() : n(0) {} Res(int v) : n(v) {} };
template<class S> struct L {
  struct H { Res value{}; int n = 7; };
  static int s(H o = {Res(10), 4}) { return o.n; }
  static int r(const H &o = {}) { return o.n; }
};
#if W == 0
int a() { L<int>::H h = {}; return h.n; }
#elif W == 1
int a() { return L<int>::r(); }
#elif W == 2
int a() { return L<int>::s(); }
#else
int n = L<int>::r();
#endif
