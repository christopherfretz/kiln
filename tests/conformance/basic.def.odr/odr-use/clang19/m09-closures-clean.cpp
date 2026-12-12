// WP-5133 odr-use matrix, M09 (clean twin): [expr.prim.lambda]: a closure's call operator, conversion function, and capture copies.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m09-closures-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
void user() {
  auto g = [](auto x) { return x; }; // never called
  (void)g;
}
