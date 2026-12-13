// Synthesized nodes where the pattern friend has no expression (or none enclosing).
struct Str { Str(); Str(const Str&); ~Str(); int n; };
Str sarr[3];
template <class T> struct H {
  T v;
  friend void z1(H) { T t; }
  friend void z2(H h) { T t; T u = t; T w(h.v); T x{}; }
  friend int z3(H) { int s = 0; for (T e : sarr) s += e.n; return s; }
  friend T z4(H h) { return h.v; }
  friend void z5(H h, T d = T()) { }
};
H<Str> hs;
void use() { z1(hs); z2(hs); z3(hs); z4(hs); z5(hs); }
