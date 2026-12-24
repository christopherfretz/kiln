// [expr.new]/9, [temp.inst]/4, spec/ast.md §5.8 "Position" (WP-6073): the
// bound of an array new-expression in a default member initializer or
// default argument holds a source location. At a use where the list has a
// value for each element its default constructor is not instantiated: one
// whose body is ill-formed is no error (`Never`). Another use of the same
// initializer has a larger bound and calls the constructor (`Some`).
//@ expect: run
//@ std: c++20
//@ stdout: full 12 2 2
//@ stdout: full argument 12 2 2
//@ stdout: full never 12 2 2
//@ stdout: full never argument 12 2 2
//@ stdout: full member 12 2 2
//@ stdout: both 121255 6 6
//@ stdout: part 1255 4 4
//@ stdout: part argument 1255 4 4
#include "Inputs/use-array-new-unbuilt.h"
#include "Inputs/use-array-new-unbuilt.inc"
