template <class T> struct H;
int nf(const H<int>&) noexcept(sizeof(int) > 2);
template <class T> struct H {
  T v;
  friend int nf(const H&) noexcept(sizeof(T) > 2);
  template <class U> friend int tf(const H& h, U u) { T t = u; U w{}; return t + h.v + w; }
  friend int da(const H& h, T d = T(3)) noexcept(noexcept(T(h.v))) { return d + h.v; }
};
H<int> hi;
int nf(const H<int>& h) noexcept(sizeof(int) > 2) { return h.v; }
int use() { return nf(hi) + tf(hi, 2L) + da(hi); }
