template <class T> constexpr auto g(T *t) -> decltype(t->nope) { return 1; }
constexpr int g(...) { return 0; }
struct S; extern S *s;
int a = g(s);
struct S { int nope; };
int b = g(s);
extern "C" int printf(const char *, ...);
S *s; int main() { printf("%d%d", a, b); }
