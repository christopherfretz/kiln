// WP-5133 odr-use matrix, M11 (clean twin): [expr.context]: a lambda body or constant expression inside an unevaluated operand is potentially evaluated.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m11-evaluated-in-unevaluated-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int only();
decltype(only()) z = 0;
