//@ expect: run
//@ std: c++20
//@ pch: Inputs/var-template-named-only-pch.h
// WP-5674: as var-template-named-only-run.cpp, with the naming and the using
// half on either side of a precompiled header: only what is used is made and
// destroyed.
#include "Inputs/var-template-named-only-pch.h"
[[gnu::destructor]] static void balanced() { if (made != gone) _Exit(50); }
int main() {
  unsigned long named = sizeof(plain<2>) + sizeof(inl<2>) + sizeof(tls<2>) + sizeof(kept<2>) + sizeof(M::in<2>) +
               sizeof(plain<4>) + sizeof(inl<4>) + sizeof(tls<4>) + sizeof(kept<4>) + sizeof(M::in<4>);
  if (!named || !names() || !only()) return 1;
  if (plain<1>.id != 1 || inl<1>.id != 1 || tls<1>.id != 1 || kept<1> != 1 || M::in<1>.id != 1) return 2;
  if (uses() != 10) return 3;
  return made == 8 ? 0 : 4;
}
