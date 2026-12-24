// A temporary that a noted initializer extends holds the value of the fold outside a constant context.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
struct F { double d = 1.0 / 0.0; int v = 1 + ice(); };
struct A { const F &f; int n; };
A a{F(), 3};
A b = {F{}, 1 + (1.0 / 0.0 > 0)};
struct C { const F &f; int n; constexpr C(const F &x) : f(x), n(x.v) {} };
C c{F()};
struct I { const int &r; double d; };
I i = {1 + ice(), 1.0 / 0.0};
const F &r = F();
constexpr const int &k = 7;
int main() { return a.f.v + b.f.v + c.n + i.r + r.v + k; }
