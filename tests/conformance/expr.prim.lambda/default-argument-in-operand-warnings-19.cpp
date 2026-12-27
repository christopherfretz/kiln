// [expr.context] (WP-6464): the default argument of a generic lambda in an unevaluated operand
// that stands in no function. Before clang 22 what is warned about only where it is evaluated is
// kept there; in a function the generic lambda drops it. Clang 22 drops both.
//@ requires: clang<22
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wextra
//@ strict-diags
//@ diag: 11:42 warning "division by zero is undefined"
//@ diag: 12:39 warning "shift count is negative"
int division = sizeof([](auto, int i = 1 / 0) { return i; });
int shift = sizeof([](auto, int i = 1 << -1) { return i; });
int in_function() { return sizeof([](auto, int i = 1 / 0) { return i; }); }
