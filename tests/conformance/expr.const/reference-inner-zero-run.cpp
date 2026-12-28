// [expr.const] (WP-5584): at level 22 main and clang 22 select the
// fallback for both GNU zero-length arrays inside an unbounded array.
//@ expect: run
//@ std: c++20
//@ args: -fclang-compat=22
//@ oracle: none
//@ xfail(kiln): WP-5584, these inner zero bounds leave the pointer's past bit clear
extern "C" int printf(const char *, ...);
struct B { int y; int z[0]; };
extern B b[];
extern int c[][0];
constexpr int f(int n) { const int &r = b[0].z[n]; return 1; }
constexpr int g(int n) { const int &r = c[0][n]; return 1; }
template <int> struct X {};
template <int N> int p(X<f(N)> *) { return 1; }
template <int N> int p(...) { return 2; }
template <int N> int q(X<g(N)> *) { return 1; }
template <int N> int q(...) { return 2; }
int main() {
  int first = p<0>(nullptr), second = q<0>(nullptr);
  printf("%d %d\n", first, second);
  int expected = __clang_major__ >= 22 ? 2 : 1;
  return first != expected || second != expected;
}
