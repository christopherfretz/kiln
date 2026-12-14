// WP-5133 odr-use matrix, M10 (clean twin): [expr.context]: an unevaluated operand inside an evaluated context stays unevaluated.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m10-unevaluated-in-evaluated-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int big();
int big2();
constexpr int cs() { return sizeof(big()); }
int dflt(int = sizeof(big2()));
