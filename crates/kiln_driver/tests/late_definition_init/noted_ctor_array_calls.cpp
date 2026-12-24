// An array that a constructor initializes fails the fold after something was noted, in a function called before
// too, and as part of what a variable read by another one holds.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
struct F { int v; constexpr F() : v(1) {} };
struct H { F f[2]; constexpr H() {} };
constexpr int g() { H h; return h.f[1].v; }
constexpr int k() { H h; return h.f[1].v; }
constexpr int m(int) { H h; return h.f[1].v; }
int twice = g() + (1.0 / 0.0 > 0) + g();
int first = (1.0 / 0.0 > 0) + k();
constexpr int known = m(3);
int again = (1.0 / 0.0 > 0) + m(3);
int before = g() + (1.0 / 0.0 > 0);
const double inf = 1.0 / 0.0;
const double two = 2.5;
int read_inf = (inf > 0) + H().f[1].v + ice();
int read_two = (two > 0) + H().f[1].v + (1.0 / 0.0 > 0) + ice();
struct K { double d; F f[2]; int n; constexpr K(double z) : d(1.0 / z), n(3 + ice()) {} };
const K object(0.0);
extern const K list[2];
const K list[2] = {K(0.0), K(1.0)};
int member = object.n;
int element = object.f[1].v + ice();
inline int local() {
  static const K r(0.0);
  static int x = r.n;
  return x;
}
int main() {
  return twice + first + known + again + before + read_inf + read_two + member + element + local() + list[1].n;
}
