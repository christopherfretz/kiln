// args: -std=c++20 -Wno-error=invalid-constexpr
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
static const int m = v + 1;
constexpr int h() { return m; }
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k; }
