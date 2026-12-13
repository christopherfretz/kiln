// Nested instantiations of OTHER entities triggered inside a friend's instantiation.
template <class U> struct Other {
  U m = U(sizeof(U) + 1);
  using arr = U[sizeof(U) + 2];
  friend bool operator==(const Other& a, const Other& b) { return a.m + 0 == b.m + 0; }
  template <class V> friend auto mix(Other o, V v) -> decltype(o.m + v) { return o.m + v; }
  static constexpr int K = sizeof(U) * 2;
};
template <class U> int deflt(U u, int k = sizeof(U) + 3, Other<U> o = Other<U>()) { return u + k + o.m; }
template <class U> constexpr U twice(U u) { return u + u; }
template <class U> struct Agg { U a = twice(U(2)); U b{sizeof(U)}; };
template <class T> struct H {
  T v;
  friend int nf(const H& h) {
    Other<T> o1, o2;
    typename Other<T>::arr a = {};
    Agg<T> g{};
    int k[Other<T>::K + twice(1)];
    return (o1 == o2) + deflt(h.v) + deflt<long>(1) + mix(o1, 2L) + a[0] + g.a + (int)sizeof(k);
  }
  friend auto nh(const H& h, Other<T> o = Other<T>()) -> decltype(mix(o, h.v)) { return mix(o, h.v); }
};
H<int> hi;
int use() { return nf(hi) + nh(hi); }
