// The class is completed between two calls: the first attempt fails, the second succeeds.
template <class T> constexpr auto f(T *t) -> decltype([](auto *p) -> decltype(p->nope) { return p->nope; }(t)) { return 1; }
constexpr int f(...) { return 0; }
struct S;
extern S *s;
int a = f(s);
struct S { int nope; };
int b = f(s);
