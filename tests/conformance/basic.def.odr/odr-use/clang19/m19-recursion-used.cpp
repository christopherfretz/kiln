// WP-5133 odr-use matrix, M19 (used twin): [basic.def.odr]/4: a function named by its own body is odr-used (kind recursive).
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m19-recursion-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int r1(int n) { return n ? r1(n - 1) : 0; }
int m2(int);
int m1(int n) { return n ? m2(n - 1) : 0; }
int m2(int n) { return n ? m1(n - 1) : 0; }
