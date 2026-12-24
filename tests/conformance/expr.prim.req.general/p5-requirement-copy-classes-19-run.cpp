// `p5-requirement-copy-classes-run.cpp` at `-fclang-compat=19`: kiln follows the standard at both
// levels, where clang 19 rejects the alias templates.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 rejects the alias templates, "substitution into constraint expression resulted in a non-constant expression"
//@ unit: Inputs/p5-requirement-copy-classes-b.cpp
#include "p5-requirement-copy-classes-run.cpp"
