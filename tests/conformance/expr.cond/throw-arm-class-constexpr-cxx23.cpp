// [expr.cond]/2.1, [expr.const]/5 (before C++26 and P3068): a throw arm of
// a conditional whose other arm is a class prvalue is not a core constant
// expression when it is evaluated; the class arm is. Reduced from GCC's
// g++.dg/cpp26/constexpr-eh16.C (PR c++/121601; WP-3845).
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:15 error "static assertion expression is not an integral constant expression"
//@ diag: 14:38 note "subexpression not valid in a constant expression"
//@ diag: 16:15 note "in call to 'foo(true)'"
struct A {
  int x;
};
constexpr A foo(bool b) { return b ? throw 42 : A{1}; }
static_assert(foo(false).x == 1);
static_assert(foo(true).x == 1);
