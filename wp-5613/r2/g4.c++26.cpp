struct S { int size; };
constexpr int ok(...) { return 0; }
template <class T, class... Ts> constexpr auto f(T *, Ts *...) -> decltype((ok(typename Ts::nope(), ^^T::nope) + ... + 0)) { return 1; }
constexpr int f(...) { return 0; }
constexpr int b = f((S *)nullptr, (int *)nullptr);
