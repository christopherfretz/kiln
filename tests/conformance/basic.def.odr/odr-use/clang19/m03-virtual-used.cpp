// WP-5133 odr-use matrix, M03 (used twin): [basic.def.odr]/8: a virtual member function that is not pure is odr-used.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m03-virtual-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct V {
  virtual void f(); // never named; key function defined elsewhere
  virtual void g() {}
};
