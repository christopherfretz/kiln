export module imglm;
export template <class T> constexpr int h(T) { return 1; }
export template <class F> struct W { F f; };
export template <class X> struct G {
  static constexpr int k = 2;
  static constexpr auto lam = [](auto x) { return (int)x * k; };
  static constexpr auto plain = [](int x) { return x + h(X{}); };
  static constexpr auto dep = [](X x) { return (int)x + (int)sizeof(X); };
  static inline auto fn = [](auto x) { return (int)x; };
  static constexpr W w{[](int x) { return x - 1; }};
  template <class Y> static constexpr auto vl = [](Y y) { return (int)y + 3; };
  static constexpr int touch = 0;
};
export inline constexpr auto nl = [](auto x) { return (int)x; };
export template <class X> inline constexpr auto vt = [](auto x) { return (int)x + (int)sizeof(X); };
export template <class X> struct C {
  static constexpr int touch = 0;
  static int call() { return nl(X{}) + vt<X>(X{}); }
};
export inline int module_use() { return G<int>::touch + G<char>::touch + C<int>::touch + C<int>::call(); }
