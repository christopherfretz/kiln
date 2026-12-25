export module template_argument_braces_calls;
export namespace calls {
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
inline int late(const C &r, C &l) { l.v = 9; return r.v; }
template <class P> int called() { C lv(2); return pick({lv}); }
template <class P> int built() { C lv(2); return Pick({lv}).v; }
template <class P> int copied() { C lv(2); return late({{lv}}, lv); }
template <class P> struct S { int member() { C lv(2); return pick({lv}) * 10 + late({{lv}}, lv); } };
}
