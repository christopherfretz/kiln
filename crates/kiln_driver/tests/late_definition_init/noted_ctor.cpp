constexpr int g(int);
enum E { A, B };
struct M { int e, k; constexpr M(int e, int k) : e(e), k(k) {} };
struct L { double d; int k; constexpr L(double d, int k) : d(d), k(k) {} };
extern const int k;
extern M m, n;
extern L l;
int seen = [] { int volatile *a = &m.k, *b = &l.k, *c = &n.k; return *a * 100 + *b * 10 + *c; }();
M m((int)(E)5, __builtin_constant_p(g(1)) ? 1 : 2);
L l(1.0 / 0.0, __builtin_constant_p(g(1)) ? 1 : 2);
M n((int)(E)5, __builtin_constant_p(k) ? 1 : 2);
extern const int k = 5;
constexpr int g(int x) { return x; }
int main() { return seen - 100; }
