// WP-5133 odr-use matrix, M10 (used twin): [expr.context]: an unevaluated operand inside an evaluated context stays unevaluated.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m10-unevaluated-in-evaluated-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int big();
int big2();
constexpr int cs() { return sizeof(big()); }
int dflt(int = sizeof(big2()));
int user() { return cs() + dflt(); }
