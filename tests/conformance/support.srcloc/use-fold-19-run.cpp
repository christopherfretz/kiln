// [support.srcloc.cons]/2, spec/ast.md §5.8 "Position" (WP-5556): an
// expression that holds a source location (a condition, a builtin's
// argument, a cast), in a default argument or default member initializer,
// has the use's value at run time as in constant evaluation: aggregate,
// constructor, default argument, and a default argument inside a default
// member initializer.
// This is kiln at clang 19's level.
//@ expect: run
//@ std: c++20
//@ args: -fclang-compat=19
//@ skip(clang): kiln at a fixed level; use-fold-run.cpp runs clang
//@ stdout: 120 constants, 0 wrong
//@ stdout: 152 run-time values, 0 wrong
#define LINE std::source_location::current().line()
#define FUNC std::source_location::current().function_name()
#include "Inputs/use-fold-forms.h"
