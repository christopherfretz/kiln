#define IC (__builtin_is_constant_evaluated() ? 1 : 2)
struct F { double d = 1.0 / 0.0; int k = IC; };
struct S { const F &x; const int &n; };
struct Q { static const F &m; };
S s = {F(), IC};
const F &x = F();
F &&y = F();
inline const F &w = F();
template <class T> const F &v = F();
const F &Q::m = F();
int f() {
  static const F &z = F();
  static S t = {F(), IC};
  return z.k * 10 + t.x.k + t.n;
}
int main() { return s.x.k + s.n + x.k + y.k + w.k + v<int>.k + Q::m.k + f(); }
