struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
template <class T> consteval bool whole() { return ^^T::size == ^^S::size; }
template <class T> consteval bool g() requires (^^T::size == ^^S::size) { return true; }
inline int use() { return P<S>::v; }
inline constexpr bool hw = whole<S>(), hg = g<S>();
