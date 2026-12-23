extern "C" int printf(const char *, ...);
extern const int b;
const int b = 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0;
int main() { static const int l = 1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0; printf("%d %d\n", *&b, *&l); }
