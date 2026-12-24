// [support.srcloc.cons]/2, [temp.inst]/3, [expr.new]/9, spec/ast.md §5.8
// "Position" (WP-6073): use-template-run.cpp at clang 19's level.
//@ expect: run
//@ std: c++20
//@ args: -fclang-compat=19
//@ skip(clang): kiln at a fixed level; use-template-run.cpp runs clang
//@ stdout: 84 values, 0 wrong
#include "Inputs/use-template.h"
#include "Inputs/use-template.inc"
