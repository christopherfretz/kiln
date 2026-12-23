struct S { int size; };
template <decltype(^^int)...> struct R {};
template <class T, class... Ts> constexpr auto f(T *, Ts *...) -> R<(sizeof(Ts), ^^T::nope)...> { return {}; }
constexpr int f(...) { return 0; }
auto a = f((S *)nullptr);
auto b = f((S *)nullptr, (int *)nullptr);
