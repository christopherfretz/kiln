// Explicit template arguments: the signature is also substituted before the specialization is formed.
struct S {};
template <class T> constexpr auto f(T t) -> decltype([](auto *p) -> decltype(p->nope) { return 0; }(&t), 0) { return 1; }
template <class T> constexpr int f(...) { return 0; }
int a = f<S>(S{}); struct X {}; int b = f<S>(S{});
