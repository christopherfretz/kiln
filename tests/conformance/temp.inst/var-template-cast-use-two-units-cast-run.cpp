//@ expect: run
//@ std: c++20
//@ unit: Inputs/var-template-cast-use-direct.cpp
// WP-5674: one unit makes the uses of `var-template-cast-use-run.cpp` through
// the casts of a template, the other directly; this one is cast.
#include "Inputs/var-template-cast-use.h"
int other();
int main() { return cast<int>() == 42 && other() == 42 && made == 6 + 6 && gone == 8 ? 0 : 1; }
