constexpr double z = 0; const double k = 1.0 / z; double r = k; int g() { const int v = k > 1 ? (__builtin_is_constant_evaluated() ? 30 : 55) : 1; return r > 1 ? v : 2; }
int main() { return g(); }
