template <class T> T dv();
struct S { using type = S; };
template <class T>
constexpr auto f(T t) -> decltype([]<class U>(U) -> decltype((void)^^U::nope, 0) { return 0; }(t)) { return 1; }
constexpr int f(...) { return 0; }
static_assert(f(S{}) == 0);
static_assert(f(S{}) == 0);
