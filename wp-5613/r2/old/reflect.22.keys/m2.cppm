export module m;
export struct S { int size; };
export template <class T, class = void> struct P { static constexpr int v = 0; };
export template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
export template <class T> consteval bool whole() { return ^^T::size == ^^S::size; }
export template <class T> consteval bool g() requires (^^T::size == ^^S::size) { return true; }
export inline int use() { return P<S>::v; }
export inline constexpr bool hw = whole<S>(), hg = g<S>();
