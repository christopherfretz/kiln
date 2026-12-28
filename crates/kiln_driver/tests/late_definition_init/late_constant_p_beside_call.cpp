constexpr int f();
int g() { return 1; }
int b = g() + (__builtin_constant_p(f()) ? 10 : 20);
constexpr int f() { return 1; }
int main() { return b; }
