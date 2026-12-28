// As depth_limit_late.cpp, for the fold that code generation makes of a failed initializer.
constexpr int late();
constexpr int f(int n) { return n ? f(n - 1) + 1 : 0; }
int v = __builtin_is_constant_evaluated() ? f(600) : late();
int shallow = __builtin_is_constant_evaluated() ? f(late()) : late();
constexpr int late() { return 6; }
int main() { return v == 6 && shallow == 6 ? 6 : 1; }
