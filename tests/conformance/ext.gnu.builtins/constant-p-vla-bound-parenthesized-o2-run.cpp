// WP-5909: `__builtin_constant_p` does not evaluate the bound of an array
// declared in its operand, and answers 0, also with parentheses round the
// declared name (docs/status/deviations.md), at -O2.
//@ expect: run
//@ std: c++20
//@ args: -O2 -Wno-everything
//@ skip(clang): clang 19/22 evaluate the bound when the name is in parentheses
//@ stdout: 0 0
#define NAME(...) (__VA_ARGS__)
#include "Inputs/constant-p-vla-bound.h"
