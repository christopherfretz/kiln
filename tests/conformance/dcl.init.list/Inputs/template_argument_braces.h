struct C {
  int v;
  C(int x) : v(x) {}
  C(const C &o) : v(o.v) {}
  ~C() {}
};
inline int pick(const C &) { return 1; }
template <class T> int pick(T &&) { return 2; }
struct Pick {
  int v;
  Pick(const C &) : v(1) {}
  template <class T> Pick(T &&) : v(2) {}
};
template <class P> int copied() { C lv(2); const C &r = {{lv}}; lv.v = 9; return r.v; }
template <class P> int called() { C lv(2); return pick({lv}); }
template <class P> int built() { C lv(2); Pick p({lv}); return p.v; }
template <class P> struct S {
  int member() { C lv(2); const C &r{{lv}}; lv.v = 9; return r.v; }
  auto lambda() { return [](auto) { C lv(2); const C &r = {{lv}}; lv.v = 9; return r.v * 10 + pick({lv}); }; }
};
template <class P> int temporary() { int i = 1; const long &r = {i}; i = 9; return int(r); }
