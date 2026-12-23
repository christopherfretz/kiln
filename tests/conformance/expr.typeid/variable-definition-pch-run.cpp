//@ expect: run
//@ std: c++20
//@ pch: Inputs/variable-definition.h
// WP-5656: the variables that evaluated `typeid` operands of a precompiled
// header name are instantiated once in the unit that uses it, in a function,
// a default argument and a template.
#include "Inputs/variable-definition.h"
int main() {
  bool ok = plain() && argument() && shared<int>() && shared<long>() && C().captures(7) && same(typeid(vr<1>), typeid(Q));
  for (int i = 1; i <= 7; ++i) if (runs[i] != 1) return i;
  return ok && runs[9] == 0 ? 0 : 100;
}
