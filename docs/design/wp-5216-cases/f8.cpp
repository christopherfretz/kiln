int ff(int);
struct S { using F = int(*)(int); operator F() const { return ff; } };
template <class T> struct H {
  T v;
  friend int sur(H h, T s) { return s(1) + h.v(2); }
  friend int lam(H h) { return [h](int y) { return y; }(1); }
};
H<S> hs;
int u = sur(hs, S{}) + lam(hs);
