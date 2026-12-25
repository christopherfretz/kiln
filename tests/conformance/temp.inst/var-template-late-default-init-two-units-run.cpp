//@ expect: run
//@ std: c++20
//@ unit: Inputs/var-template-late-default-init-other.cpp
// WP-5674: [temp.inst]/7, [basic.def.odr]/15: two units that use the same
// static data member templates before their definitions share one object
// each, constructed and destroyed once.
#include "Inputs/var-template-late-default-init.h"
extern "C" [[noreturn]] void _Exit(int);
int other();
[[gnu::destructor]] static void balanced() { if (made != gone) _Exit(50); }
int main() {
  // The other unit sees what this one wrote: 4 * 7, then 4 * 8.
  if (use() != 28 || other() != 32) return 1;
  // m, u[0], u[1], u[2], p, s.
  return made == 6 ? 0 : 2;
}
