// WP-5909: at -O0 nothing makes the arguments constants, and
// `__builtin_constant_p` of a call to a `const` or `pure` function is 0.
//@ expect: run
//@ std: c++20
//@ args: -O0 -Wno-everything
//@ stdout: 0 0 0 0 -1 000000000 00000 00000 000 0000000 0
#include "Inputs/constant-p-const-call.h"
