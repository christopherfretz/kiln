// Two lambdas in one signature, called three times with S and once with Q.
struct S {}; struct Q {};
template <class T> constexpr auto f(T t) -> decltype([](auto *p) -> decltype(p->nope) { return 0; }(&t), 0) { return 1; }
template <class T> constexpr auto f(T t) -> decltype([](auto *p) { return 0; }(&t), [](auto *p) -> decltype(p->nope2) { return 0; }(&t)) { return 1; }
constexpr int f(...) { return 0; }
int a = f(S{}), b = f(S{}); struct X {}; int c = f(S{}), d = f(Q{});
