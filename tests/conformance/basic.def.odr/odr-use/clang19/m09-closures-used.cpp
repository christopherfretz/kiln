// WP-5133 odr-use matrix, M09 (used twin): [expr.prim.lambda]: a closure's call operator, conversion function, and capture copies.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m09-closures-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct Cap { Cap(); Cap(const Cap &); ~Cap(); };
void helper();
void user() {
  auto l = [] { return 1; };
  l();
  int (*fp)() = [] { return 2; };
  Cap c;
  auto lc = [c] {};
  auto never = [] { helper(); }; // the body is a definition: helper is used
  (void)fp; (void)lc; (void)never;
}
