// derivation-being-defined.cpp in C++23: the same answers in every mode
// (WP-5056). Matches clang 19 and 22.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 12:40 error "no viable conversion from 'D1' to 'Meta'"
//@ diag: 17:30 error "no viable conversion from 'D3' to 'Meta'"
//@ diag: 21:28 error "no viable conversion from 'D5' to 'Meta5'"
#include "Inputs/being-defined-bases.h"
struct D1 : Meta {
  static D1 &self();
  static constexpr int k = sizeof(Meta{self()});
};
struct D3 : Meta {
  static D3 &self();
  static char take(Meta); static int take(...);
  static_assert(sizeof(take({self()})) == 1);
};
struct D5 : Meta5 {
  static D5 &self();
  using T = decltype(Meta5{self()});
};
