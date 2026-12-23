constexpr double z = 0; int g() { const int v = 1.0 / z > 1 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return v; }
int main() { return g(); }
