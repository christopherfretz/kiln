// WP-5133 odr-use matrix, M16 (used twin): [temp.inst]: a specialization's uses, rolled up to its template as via-specialization.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m16-specializations-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
template <class T> struct C {
  void f() {}
  void g() {}
};
template <class T> T vt = T();
template <class T> void ex(T) {}
template void ex<int>(int);
template <class T> int lc() {
  struct L { int m() { return 1; } };
  return L().m();
}
void user() {
  C<int> c;
  c.f();
  int *p = &vt<int>;
  lc<int>();
  auto gl = [](auto x) { return x; };
  gl(1);
  (void)p;
}
