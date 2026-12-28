// [expr.const] (WP-5584): the outer array has no bound. The inner array,
// array member and scalar member each have a known end.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
extern int a[][2];
struct A { int x[2]; int y; };
extern A s[];
constexpr int f(int n) { const int &r = a[0][n]; return 1; }
constexpr int g(int n) { const int &r = s[0].x[n]; return 1; }
constexpr int h(int n) { const int &r = *(&s[0].y + n); return 1; }
int main() {
  printf("%d %d %d\n", __builtin_constant_p(f(2)), __builtin_constant_p(g(2)),
         __builtin_constant_p(h(1)));
}
