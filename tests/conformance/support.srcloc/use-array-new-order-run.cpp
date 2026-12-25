// [expr.new]/9, [temp.inst]/4, spec/ast.md §5.8 "Position" (WP-6073): one
// initializer is used with a bound that leaves no element of its array
// new-expression out and with a larger one, in both orders: each use has
// its own bound, and the larger one the default constructor.
//@ expect: run
//@ std: c++20
//@ stdout: large, small 5555 2222
//@ stdout: small, large 2222 5555
//@ stdout: nested 22 55
//@ stdout: pending 222 5575 7
#include "Inputs/use-array-new-order.h"
#include "Inputs/use-array-new-order.inc"
