// WP-4059: the specializations inherit the primary's class-delayed default.
template<class F> constexpr int call(F f) { return f(); }
struct S {
  template<class T> static constexpr int f(T, int x = call([] { return 4; })) {
    return x;
  }
  template<> inline int f<char>(char, int x) {
    return x + call([] { return 40; });
  }
  template<> int f<short>(short, int x) { return x; }
};
int u() { return S::f('a') + S::f((short)1) + S::f(1); }
