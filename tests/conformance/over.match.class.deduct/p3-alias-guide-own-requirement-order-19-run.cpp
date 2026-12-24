// `p3-alias-guide-own-requirement-order-run.cpp` at `-fclang-compat=19`: kiln
// gives the same answers at both levels.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 takes `sizeof(Y) == 2` in the guide's argument for true
#include "p3-alias-guide-own-requirement-order-run.cpp"
