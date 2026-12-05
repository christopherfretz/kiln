// [dcl.typedef]/9 (WP-4096): two-TU link-and-run test sharing anonymous
// classes and enumerations named for linkage purposes by alias-declarations
// across namespace scope, nested namespace scope, class scope, and class
// templates. Both TUs call inline member functions and pass the alias-named
// types across TU boundaries, verifying external mangled names and linkonce_odr
// deduplication.
//@ expect: run
//@ std: c++20
//@ args: -Wno-non-c-typedef-for-linkage %{test_dir}/Inputs/alias-linkage-name-tu2.cpp
//@ stdout: 11 20 9 5 14 4 12 4
#include "Inputs/alias-linkage-name-wp4096.h"

extern "C" int printf(const char *, ...);

int main() {
  UA a{10};
  N::NA na{7};
  O::UB b{7};
  OT<int>::UB otb{7};
  int r1 = tu2_ua(a);
  int r2 = tu2_ue(E1);
  int r3 = tu2_na(na);
  int r4 = tu2_ne(N::NE0);
  int r5 = tu2_ub(b);
  int r6 = tu2_ube(O::B1);
  int r7 = tu2_ot(otb);
  int r8 = tu2_ote(OT<int>::TE0);
  // Also call inline methods in TU1 to verify linkonce_odr dedup with TU2.
  if (a.f() != r1 || na.f() != r3 || b.g() != r5 || otb.g() != r7) {
    return 1;
  }
  printf("%d %d %d %d %d %d %d %d\n", r1, r2, r3, r4, r5, r6, r7, r8);
  return 0;
}
