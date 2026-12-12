// WP-5133 odr-use matrix, M14 (used twin): [dcl.fct.default]: a default argument is used only by a call that omits the argument.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m14-default-args-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int da();
void fd(int = da());
void user() { fd(); }
