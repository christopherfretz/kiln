// [expr.new], [support.srcloc.cons]/2, spec/ast.md §5.8 "Position"
// (WP-5556): use-array-new-run.cpp at clang 19's level.
//@ expect: run
//@ std: c++20
//@ args: -fclang-compat=19
//@ skip(clang): kiln at a fixed level; use-array-new-run.cpp runs clang
//@ stdout: 68 values, 0 wrong
#include "Inputs/use-array-new.h"
