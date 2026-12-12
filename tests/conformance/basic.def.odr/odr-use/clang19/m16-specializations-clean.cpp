// WP-5133 odr-use matrix, M16 (clean twin): [temp.inst]: a specialization's uses, rolled up to its template as via-specialization.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m16-specializations-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
template <class T> struct C {
  void f() {}
};
C<int> c; // C<int>::f is never called
template <class T> decltype(T::nope) fs(T);
void fs(...);
void user() {
  auto gl = [](auto x) { return x; }; // never called
  (void)gl;
  (void)sizeof(fs(1), 0);
}
