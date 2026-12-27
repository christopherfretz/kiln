// WP-5909: `__builtin_constant_p` does not evaluate an operand that destroys an
// object, calls a function in a variable length array's bound or takes a
// variable argument, and answers 0 for it, at -O2, where the optimizer answers
// 1 for the first five.
//@ expect: run
//@ std: c++20
//@ args: -O2 -Wno-everything
//@ stdout: 11111 0 00000000 00000000 00000 1 0
#include "Inputs/constant-p-not-evaluated.h"
