// [expr.spaceship]/4, [expr.const]/21: the narrowing check of `<=>` sees
// the value of a constexpr call in a braced-init-list in an unevaluated
// operand, and not elsewhere in the operand, where the function is not
// instantiated (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13:10 error "argument to 'operator<=>' cannot be narrowed from type 'int' to 'unsigned int'"
#include <compare>

template <int N> constexpr int fn() { return N; }

decltype(int{((fn<1>() <=> 1u), 1)}) *p1;
decltype(fn<2>() <=> 1u) *p2;
