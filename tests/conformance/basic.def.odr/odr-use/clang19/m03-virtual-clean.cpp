// WP-5133 odr-use matrix, M03 (clean twin): [basic.def.odr]/8: a virtual member function that is not pure is odr-used.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m03-virtual-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct P {
  virtual void f() = 0;
};
void call(P &p) {
  p.f(); // a virtual call of a pure virtual function
  void (P::*pm)() = &P::f;
  (void)pm;
}
