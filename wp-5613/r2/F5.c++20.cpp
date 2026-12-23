struct S { using type = S; };
template <class T>
constexpr auto f(T t) -> decltype([]<class U>(U *p) -> decltype(p->nope) { return 0; }(&t)) { return 1; }
constexpr int f(...) { return 0; }
static_assert(f(S{}) == 0);
static_assert(f(S{}) == 0);
