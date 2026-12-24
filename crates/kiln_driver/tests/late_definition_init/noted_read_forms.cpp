// A constant whose initializer is noted, read in every kind of context.
#define ICE (__builtin_is_constant_evaluated() ? 100 : 0)
const int n = (1.0 / 0.0 > 1 ? 3 : 4) + ICE;
const double d = 1.0 / 0.0;
struct P { int a; }; const P p = {(1.0 / 0.0 > 1) + ICE};
int a = n; int b = __builtin_constant_p(n) ? n : 9; int c[__builtin_constant_p(n) ? 1 : 2];
int e = __builtin_constant_p(p.a) ? p.a : 9; int f = p.a; const int m = n + 1; int g = m;
int h = __builtin_constant_p(d > 1) ? 1 : 2;
struct B { int w : __builtin_constant_p(n) ? 3 : 4; };
template <int N> int t = N; int i = t<__builtin_constant_p(n) ? 1 : 2>;
int main() { return a + b + e + f + g + h + sizeof c + i; }
