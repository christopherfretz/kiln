// [expr.const] (WP-5584): a definition without an initializer gives the
// array a bound even if its storage still has the type of the first declaration.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
struct Z { static int a[]; };
int Z::a[0];
extern int b[];
int b[3];
constexpr int f(int n) { const int &r = Z::a[n]; return 1; }
constexpr int g(int n) { const int &r = b[n]; return 1; }
struct P { static int a[]; };
int P::a[2];
constexpr int h(int n) { const int &r = P::a[n]; return 1; }
template <int> struct X {};
template <int N> int pick(X<f(N)> *) { return 1; }
template <int N> int pick(...) { return 2; }
int main() {
  printf("%d %d %d\n", pick<0>(nullptr), __builtin_constant_p(f(0)),
         __builtin_constant_p(g(3)));
  // A positive bound must supply the actual size, including the last element.
  return !__builtin_constant_p(g(2)) || !__builtin_constant_p(h(1)) ||
         __builtin_constant_p(h(2)) != (__clang_major__ < 22);
}
