// Objects that are not constant only because of a floating division by zero, decided where the unit ends:
// folded outside a constant context, but a reference to its own temporary and an array a constructor fills.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
struct L { double v; int n; constexpr L(double x) : v(x), n(1 + ice()) {} };
struct F { double d = 1.0 / 0.0; int n = 1 + ice(); };
inline int f() {
  static L l(1.0 / 0.0);
  static F d;
  static const F &r = F();
  static int i = (1.0 / 0.0 > 0) + ice();
  return l.n + d.n + r.n + i;
}
template <int N> int t() {
  static L l(1.0 / N);
  static F a[2];
  return l.n + a[1].n;
}
template <int N> struct S { static L m; static const F &r; static const int c; };
template <int N> L S<N>::m(1.0 / N);
template <int N> const F &S<N>::r = F();
template <int N> const int S<N>::c = (1.0 / N > 0) + ice();
int main() { return f() + t<0>() + S<0>::m.n + S<0>::r.n + S<0>::c; }
