export module lambda_member_mod;
export template <class T> int h(T) { return 0; }
export template <class X> struct G {
  static constexpr auto lam = [](auto x) { return (int)x; };
  static constexpr auto plain = [](int x) { return x + h(X{}); };
  static constexpr auto dep = [](X x) { return (int)x + (int)sizeof(X); };
  template <class Y> static constexpr auto vl = [](Y y) { return (int)y; };
  static constexpr int touch = 0;
};
export inline constexpr auto nl = [](auto x) { return (int)x; };
export template <class X> struct C { static constexpr int touch = 0; static int call() { return nl(X{}); } };
export inline int module_use() { return G<int>::touch + G<char>::touch + C<int>::touch + C<int>::call(); }
