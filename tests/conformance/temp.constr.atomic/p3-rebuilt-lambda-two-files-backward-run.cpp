// [basic.def.odr], [temp.param]/18: two closures in the default template
// arguments of a generic lambda in a function template. Two files use the
// specializations of the lambda in different orders, so a closure numbered in
// the order of the uses would give one symbol to two functions. The linker
// keeps the first file's: this test and its twin
// (p3-rebuilt-lambda-two-files-forward-run.cpp) have the two link orders (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 find no call operator in `constrained`
//@ unit: Inputs/p3-rebuilt-lambda-two-files-backward.cpp
#include "Inputs/p3-rebuilt-lambda-two-files.h"
int main() {
  BACKWARD;
  return WRONG + other() * 2;
}
