// [expr.new], [support.srcloc.cons]/2, spec/ast.md §5.8 "Position"
// (WP-5556): the initializer of an array new-expression whose elements use
// a default member initializer with a source location. The elements are
// initialized one by one, also where the whole list is a constant, so what
// has no run-time form (sizeof, alignof, the mask of
// __builtin_isfpclass, the type of __builtin_object_size, the probability
// of __builtin_expect_with_probability) needs its value for each use.
//@ expect: run
//@ std: c++20
//@ stdout: 68 values, 0 wrong
#include "Inputs/use-array-new.h"
