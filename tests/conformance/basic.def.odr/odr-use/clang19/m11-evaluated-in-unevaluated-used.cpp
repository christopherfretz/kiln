// WP-5133 odr-use matrix, M11 (used twin): [expr.context]: a lambda body or constant expression inside an unevaluated operand is potentially evaluated.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m11-evaluated-in-unevaluated-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int h1();
constexpr int h3() { return 3; }
constexpr int h3b() { return 1; }
int h4();
template <int N> struct I {};
template <class T> auto dr(T) { return h4(); }
void user() {
  using T1 = decltype([] { return h1(); });
  int n = sizeof(int[h3()]);
  decltype(I<h3b()>{}) i;
  decltype(dr(0)) y = 0; // dr<int>'s body is instantiated to deduce its type
  (void)n; (void)i; (void)y;
}
