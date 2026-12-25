// WP-5909: at -O2 the optimizer answers `__builtin_constant_p` of a call to a
// `const` or `pure` function, also in a statement expression.
//@ expect: run
//@ std: c++20
//@ args: -O2 -Wno-everything
//@ stdout: 1 1 1 1 50331648 111111111 11111 11111 000 0000000 0
#include "Inputs/constant-p-const-call.h"
