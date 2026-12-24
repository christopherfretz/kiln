constexpr int late(int);
constexpr int f(int n) { return n ? f(n - 1) + 1 : 0; }
int v = __builtin_constant_p(late(1)) ? 1 : f(600);
constexpr int late(int i) { return i; }
int main() { return v == 600 ? 6 : v; }
