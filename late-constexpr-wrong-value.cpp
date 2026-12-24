extern "C" int printf(const char *, ...);
constexpr int e(); int b = e(); constexpr int e() { return __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { printf("%d\n", b); }
