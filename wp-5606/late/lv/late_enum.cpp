enum E { A, B = 3 }; constexpr int f(int); int g() { const int v = f(5) == 5 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return v; } constexpr int f(int n) { return (int)E(n); }
int main() { return g(); }
