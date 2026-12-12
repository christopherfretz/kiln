// WP-5133 odr-use matrix, M17 (clean twin): [temp.res.general]/6: a non-dependent name in a template that is never instantiated is not an odr-use (kind pattern).
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m17-patterns-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
void p1();
int p2;
struct PS { static void sf(); };
template <class T> void never(T) {
  p1();
  p2 = 1;
  PS::sf();
}
template <class T> struct NC { void m() { p1(); } };
NC<int> nc; // the class is instantiated, NC<int>::m is not
