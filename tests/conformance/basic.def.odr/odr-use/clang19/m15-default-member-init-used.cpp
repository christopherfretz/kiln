// WP-5133 odr-use matrix, M15 (used twin): [class.base.init]/9, [dcl.init.aggr]/5: a default member initializer is used only by an initialization that consumes it.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m15-default-member-init-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int d1();
int d2();
int d3();
int d4();
int gv;
struct I { int x = d1(); };          // the implicit default constructor consumes it
struct A { int x; int y = d2(); };   // aggregate initialization that omits y
struct D { int x; int y = d3(); };   // designated initialization that omits y
struct K { int x = d4(); K() {} };   // a constructor that does not initialize x
struct V { int *p = &gv; };          // a variable named by the initializer
void user() {
  I i;
  A a{1};
  D d{.x = 1};
  K k;
  V v;
}
