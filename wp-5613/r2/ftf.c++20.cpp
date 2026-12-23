// The class is completed between two calls; both attempts fail, on other names.
template <class T> constexpr auto f(T *t) -> decltype([](auto *p) -> decltype(p->yes, p->nope) { return p->nope; }(t)) { return 1; }
constexpr int f(...) { return 0; }
struct S;
extern S *s;
int a = f(s);
struct S { int yes; };
int b = f(s);
