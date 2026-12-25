export module extent_var_init_order_mod;
export template <int N> struct I { static constexpr int n = N; };
export template <class U> struct Y { int i; constexpr Y(U u) : i(u) {} };
export struct S { constexpr operator int() const { return Y<int>(2).i; } };
export template <class T> constexpr T v = S();
export template <class T> constexpr int w = S();
export constexpr int use() { return v<int> + w<int>; }
export inline constexpr int sum = use();
