template <class T> T dv();
struct S { int size; };
constexpr int ok(...) { return 0; }
template <class T, class... Ts> constexpr auto f(T *, Ts *...) -> decltype((void)ok((ok((Ts *)nullptr), ok(^^T::nope))...), 0) { return 1; }
template <class T> constexpr int f(...) { return 0; }
constexpr int a = f<S>((S *)nullptr);
constexpr int b = f<S>((S *)nullptr, (int *)nullptr);
