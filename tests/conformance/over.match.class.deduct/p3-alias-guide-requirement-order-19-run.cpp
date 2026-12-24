// `p3-alias-guide-requirement-order-run.cpp` at `-fclang-compat=19`: kiln gives the
// same answers at both levels.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 rejects the alias templates, "substitution into constraint expression resulted in a non-constant expression"
#include "p3-alias-guide-requirement-order-run.cpp"
