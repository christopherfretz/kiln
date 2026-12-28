// [expr.const] (WP-5584, WP-6481): at level 22 both inner zero bounds
// prevent constant evaluation, selecting the fallback overloads.
//@ expect: run
//@ std: c++20
//@ requires: clang>=22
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
