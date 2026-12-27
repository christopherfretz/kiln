// GNU `packed` on a friend declaration after the definition of a class
// template, in two units: one has instantiated another specialization before the
// friend, the other none. Both lay out S<short>, which each instantiates after
// it, alike, as with g++ 13, 14 and 16.1. clang 19 and 22 pack it in neither
// (4 8; 4 8 42). spec/sema-templates.md "Attributes of a specialization"
// (WP-6197).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 drop the attribute in both units
//@ unit: Inputs/template-redecl-friend-two-units.cpp
//@ stdout: 3 4
//@ stdout: 3 4 42
extern "C" int printf(const char *, ...);
#include "Inputs/template-redecl-friend-two-units.h"
#include "Inputs/template-redecl-friend-two-units-friend.h"
void other(Holds *h);
int main() {
  Holds h{};
  h.last = 42;
  printf("%d %d\n", (int)sizeof(S<short>), (int)__builtin_offsetof(Holds, last));
  other(&h);
}
