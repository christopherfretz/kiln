template <class T> constexpr auto f(T *t) -> decltype([](auto *p) -> decltype(p->nope) { return p->nope; }(t)) { return 1; }
constexpr int f(...) { return 0; }
struct S; extern S *s;
int a = f(s);
struct S { int nope; };
int b = f(s);
extern "C" int printf(const char *, ...);
S *s; int main() { printf("%d%d", a, b); }
