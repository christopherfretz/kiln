constexpr int f();
int s = (1.0 / 0.0 > 0) + (__builtin_constant_p(f()) ? 10 : 20);
constexpr int f() { return 1; }
int main() { return s; }
