template <class T> T dv();
struct S { using type = S; };
template <class U> constexpr auto g(U p) -> decltype(p.nope) { return 0; }
template <class T> constexpr auto f(T t) -> decltype(g(t)) { return 1; }
constexpr int f(...) { return 0; }
int use() { return f(S{}); }
