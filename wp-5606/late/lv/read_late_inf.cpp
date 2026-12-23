constexpr double z = 0; extern const double k; int g() { const int v = k > 1 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return v; } const double k = 1.0 / z;
int main() { return g(); }
