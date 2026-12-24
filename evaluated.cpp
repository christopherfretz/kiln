constexpr int late();
constexpr int f(int n) { return n ? f(n - 1) + 1 : 0; }
int v = __builtin_is_constant_evaluated() ? f(600) : late();
constexpr int late() { return 600; }
int main() { return v == 600 ? 6 : v; }
