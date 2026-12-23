//@ args: -std=c++20 -w -fconstexpr-steps=100000000
// WP-5683 / WP-5872: a loop constructs `P p[8]`
struct P { int a; constexpr P(int x = 1) : a(x) {} };
constexpr int run(int n) { int s = 0; for (int i = 0; i < n; ++i) { P p[8]; s += p[i & 7].a; } return s; }
static_assert(run(400000) == 400000);
