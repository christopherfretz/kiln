// [expr.new]/9, [dcl.init.aggr], spec/ast.md §5.8 "Position" (WP-5556):
// a list longer than the bound of an array new-expression in a default
// member initializer is an error by the bound where it is written, also
// where a use would have a larger one, as in clang 19 and 22.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 11:53 error "excess elements in array initializer"
#include <source_location>
constexpr int line(std::source_location s = std::source_location::current()) { return (int)s.line(); }
struct A { int *p = new int[line() < 50 ? 1 : 3]{1, 2}; };
struct B { int *p = new int[line() < 50 ? 2 : 3]{1, 2}; };
#line 100
B b{};
