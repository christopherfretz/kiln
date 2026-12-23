constexpr double f(int); inline int g() { const int v = f(0) != 0 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return +v; } constexpr double f(int n) { return 0.0 / n; }
int main() { return g(); }
