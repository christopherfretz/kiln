// A lambda in the instantiated default of an inline function template
// has one corresponding closure across translation units. Its conversion
// returns the same function pointer from each caller.
//@ expect: run
//@ unit: Inputs/inline-default-arg-closure-other.cpp
#include "Inputs/inline-default-arg-closure.h"

Callback from_other_tu();

int main() {
  Callback here = get_callback(1);
  Callback other = from_other_tu();
  Callback different = get_callback(1L);
  return here == other && here != different && here() == 8 ? 0 : 1;
}
