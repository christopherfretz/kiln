// WP-5133 odr-use matrix, M06 (clean twin): [basic.def.odr]/9: an implicitly defined assignment operator is odr-used when selected, and it uses the members' assignments.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m06-assignment-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct A { A &operator=(const A &); };
struct B {
  A a;
  B &operator=(const B &) = default; // never used, never defined
};
