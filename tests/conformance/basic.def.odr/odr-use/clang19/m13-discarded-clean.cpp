// WP-5133 odr-use matrix, M13 (clean twin): [stmt.if]/2, [basic.def.odr]/11: a name in a discarded statement needs no definition.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m13-discarded-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
void d1();
void d3();
struct W { void m(); };
void user() {
  if constexpr (false) {
    d1();
  }
}
template <class T> void tf(T t) {
  if constexpr (sizeof(T) > 100) {
    t.m();
  }
}
template <class T> void tn(T) {
  if constexpr (false) {
    d3();
  }
}
void inst() {
  tf(0);
  tn(0);
}
