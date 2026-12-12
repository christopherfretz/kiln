// WP-5133 odr-use matrix, M15 (clean twin): [class.base.init]/9, [dcl.init.aggr]/5: a default member initializer is used only by an initialization that consumes it.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m15-default-member-init-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
int d1();
int d2();
int d3();
int d4();
int gv;
struct N { int x = d1(); int *p = &gv; }; // never constructed
struct E { int x = d2(); E() : x(1) {} E(int) : x(2) {} }; // every constructor initializes x
E e;
struct A { int x; int y = d3(); };
A a{1, 2};                           // aggregate initialization gives y
struct D { int x; int y = d4(); };
D dd{.x = 1, .y = 2};                // designated initialization gives y
