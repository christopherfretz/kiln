// WP-5133 odr-use matrix, M14 (clean twin): [dcl.fct.default]: a default argument is used only by a call that omits the argument.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m14-default-args-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int db();
int dc();
void fe(int = db());
void fg(int = dc());
void user() { fe(1); }
