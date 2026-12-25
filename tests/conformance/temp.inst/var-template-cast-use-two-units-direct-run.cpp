//@ expect: run
//@ std: c++20
//@ unit: Inputs/var-template-cast-use-cast.cpp
// WP-5674: one unit makes the uses of `var-template-cast-use-run.cpp` through
// the casts of a template, the other directly; this one is direct.
#include "Inputs/var-template-cast-use.h"
int other();
int main() { return direct() == 42 && other() == 42 && made == 6 + 6 && gone == 8 ? 0 : 1; }
