import m;
extern "C" int printf(const char *, ...);
struct Any { template <class T> Any(T &) {} };
int g(Any) { return 9; }
int main() { printf("%d%d", in(), call(mk())); return in() == 1 && call(mk()) == 1 ? 0 : 1; }
