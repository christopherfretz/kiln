// [temp.param]/18, [basic.def.odr]: two member templates whose default
// arguments are generic lambdas constrained on the template's own parameter,
// used in one order here and in the other order in the second file: no lambda
// takes the symbol of another one (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ unit: Inputs/p3-rebuilt-lambda-default-argument-two-files.cpp
//@ skip(clang): clang 19 and 22 find no viable overload in `third` and `fourth`
#include "Inputs/p3-rebuilt-lambda-default-argument-two-files.h"
int main() {
  if (S<int>::first(1) != 4 || S<int>::first('a') != 4) return 1;
  if (S<int>::second(1) != 7 || S<int>::second('a') != 7) return 2;
  if (S<int>::third(1) != 5 || S<int>::third('a') != 6) return 3;
  if (S<int>::fourth(1) != 8 || S<int>::fourth('a') != 9) return 4;
  return other() * 10;
}
