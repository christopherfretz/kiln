struct S { int size; };
constexpr int ok(...) { return 0; }
template <class... Ts> struct L {};
template <class T, class... Ts> constexpr auto f(T *, Ts... t) -> L<decltype(ok(t.nope, ^^T::nope))...> { return {}; }
constexpr int f(...) { return 0; }
constexpr int b = f((S *)nullptr, S{});
