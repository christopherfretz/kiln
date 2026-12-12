// WP-5133 odr-use matrix, M20 (used twin): the pinned example, reduced from real code: H::test in sizeof is not an odr-use; called in an initializer it is.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m20-pinned-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct H {
  template <class U> static char test(U *);
  static long test(...);
  static const bool v = sizeof(test<int>(nullptr)) == 1;
};
char c = H::test<int>(nullptr);
