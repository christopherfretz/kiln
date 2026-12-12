// WP-5133 odr-use matrix, M19 (clean twin): [basic.def.odr]/4: a function named by its own body is odr-used (kind recursive).
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m19-recursion-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int nr() { return 0; }
