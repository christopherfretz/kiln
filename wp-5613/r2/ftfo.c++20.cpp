// As ftf without a closure: what the table does today for an ordinary template.
template <class T> constexpr auto g(T *p) -> decltype(p->yes, p->nope) { return 1; }
constexpr int g(...) { return 0; }
template <class T> constexpr auto f(T *t) -> decltype(g<T>(t), t->no2) { return 1; }
constexpr int f(...) { return 0; }
struct S;
extern S *s;
int a = f(s);
struct S { int yes; };
int b = f(s);
