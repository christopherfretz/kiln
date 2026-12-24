// `p5-requirement-copy-parameters.cpp` at `-fclang-compat=19`: kiln follows the standard at both
// levels, where clang 19 rejects the alias templates.
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang 19 rejects the alias templates, "substitution into constraint expression resulted in a non-constant expression"
#include "p5-requirement-copy-parameters.cpp"
