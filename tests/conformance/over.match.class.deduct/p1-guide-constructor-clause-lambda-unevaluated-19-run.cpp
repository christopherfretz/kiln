// `p1-guide-constructor-clause-lambda-unevaluated-run.cpp` at `-fclang-compat=19`: kiln gives the
// same answers at both levels.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 leaves a constructor's trailing requires-clause out of its guide and deduces another class
#include "p1-guide-constructor-clause-lambda-unevaluated-run.cpp"
