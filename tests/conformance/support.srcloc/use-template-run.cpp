// [support.srcloc.cons]/2, [temp.inst]/3, [expr.new]/9, spec/ast.md §5.8
// "Position" (WP-6073): the bound of an array new-expression and an index
// of __builtin_offsetof that hold a source location, in a default member
// initializer or default argument that an instantiation substitutes. Each
// use has its own, as where the initializer is not substituted.
//@ expect: run
//@ std: c++20
//@ stdout: 84 values, 0 wrong
#include "Inputs/use-template.h"
#include "Inputs/use-template.inc"
