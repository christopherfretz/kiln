// `p1-member-template-guide-ctor-constraint-order-clang22.cpp` at `-fclang-compat=19`: kiln gives the
// same answers at both levels.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 leaves a constructor's trailing requires-clause out of its guide and chooses the written guide
#include "p1-member-template-guide-ctor-constraint-order-clang22.cpp"
