//@ expect: run
//@ std: c++20
//@ unit: Inputs/var-template-named-only-uses.cpp
//@ unit: Inputs/var-template-named-only-names.cpp
// WP-5674: [temp.inst]/7: a variable template specialization named in an
// unevaluated operand is declared, its definition is not instantiated. The
// unit that only names it must not define it: the linker keeps the first of
// two weak definitions. Here the unit that uses the variables comes first.
#include "Inputs/var-template-named-only.h"
extern "C" [[noreturn]] void _Exit(int);
// After the destructors of all variables: nothing is destroyed unmade.
[[gnu::destructor]] static void balanced() { if (made != gone) _Exit(50); }
int main() {
  if (named()) return 40;
  if (int wrong = used()) return wrong;
  return made == 14 ? 0 : 41;
}
