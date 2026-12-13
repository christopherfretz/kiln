#define SQ(x) ((x) * (x))
#define TWICE(e) e + e
#define ID(x) x
#define FRIENDS(n1, n2) \
  friend int n1(const H& h) { return SQ(h.v) + TWICE(h.v); } \
  friend int n2(const H& h) { return SQ(h.v + 1) - TWICE(ID(h.v)); }
#define CAT(a, b) a##b
template <class T> struct H {
  T v;
  T CAT(v, 2);
  FRIENDS(ma, mb)
  friend auto mh(const H& h) -> decltype(SQ(h.v) + SQ(h.v2)) { return SQ(h.v) + SQ(h.CAT(v, 2)); }
  friend int mc(const H& h) { return SQ(SQ(h.v)) + ID(ID(h.v)) + TWICE(TWICE(h.v2)); }
};
H<int> hi;
int use() { return ma(hi) + mb(hi) + mh(hi) + mc(hi); }
