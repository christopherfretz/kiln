// args: -std=c++20
// expect: ir @k = dso_local global i32 7
int run() { return 7; }
extern const int v;
static const int m = v + 1;
int h() { return m + 1; }
extern const int v = 4;
constexpr int c = __builtin_constant_p(m) ? 6 : 7;
int k = c;
int main() { return k; }
