// The default and body lambdas of a friend function template must keep
// distinct names when linking independently instantiated objects.
//@ expect: run
//@ clang-unit: Inputs/friend-template-default-arg-clang.cpp
#include "Inputs/friend-template-default-arg.h"

int from_clang();

int main() {
  return from_clang() == 550 && ft(1, S{}) == 220 && fr(1, R<int>{}) == 330
             ? 0 : 1;
}
