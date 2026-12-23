const int b = 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0;
struct S { static const int m; }; const int S::m = 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0;
int f() { static const int l = 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0; return l; }
const int *pb = &b;
extern "C" int printf(const char *, ...);
int main() { printf("b=%d m=%d l=%d\n", *pb, *&S::m, f()); }
