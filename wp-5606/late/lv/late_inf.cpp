constexpr double f(int); int g() { const int v = f(0) > 1 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return v; } constexpr double f(int n) { return 1.0 / n; }
int main() { return g(); }
