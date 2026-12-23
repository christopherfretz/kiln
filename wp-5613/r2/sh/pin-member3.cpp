template <class T> T dv();
struct S { using type = S; };
template <class T> constexpr auto f(T t) -> decltype([](auto x) -> decltype(x.nope) { return 0; }(t)) { return 1; }
constexpr int f(...) { return 0; }
inline int use() { return f(S{}) + f(S{}) + f(S{}); }
