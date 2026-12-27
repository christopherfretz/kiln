// [support.srcloc.cons]/2, spec/ast.md §5.8 "Position" (WP-5556): an
// expression that holds a source location (a condition, a builtin's
// argument, a cast), in a default argument or default member initializer,
// has the use's value at run time as in constant evaluation: aggregate,
// constructor, default argument, and a default argument inside a default
// member initializer.
// The builtins themselves: clang 19 and 22 evaluate such an expression at
// run time where it is written, unlike their constant evaluation and GCC
// (docs/status/deviations.md).
// This is kiln at clang 19's level.
//@ expect: run
//@ std: c++20
//@ args: -fclang-compat=19
//@ skip(clang): clang's run-time value is not its constant value
//@ stdout: 120 constants, 0 wrong
//@ stdout: 152 run-time values, 0 wrong
#define LINE __builtin_LINE()
#define FUNC __builtin_FUNCTION()
#include "Inputs/use-fold-forms.h"
