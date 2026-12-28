constexpr int f();
int a = f() + (__builtin_constant_p(f()) ? 10 : 20);
constexpr int f() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return a; }
