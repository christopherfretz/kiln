#include "lambda-default-arg-address.h"

int (*tu2_b_direct())(int, long) {
  constexpr int (*p)(int, long) = &B::h<int, long>;
  return p;
}

int (*tu2_b_retarget())(int, long) {
  using namespace A;
  using namespace B;
  constexpr int (*p)(int, long) = &h<int>;
  return p;
}

int (*tu2_n_exp())(int) {
  int (*p)(int) = &N::g<int>;
  return p;
}

int (*tu2_n_ded())(int) {
  int (*p)(int) = &N::g;
  return p;
}

int (*tu2_c_mem())(int) {
  int (*p)(int) = &C::m<int>;
  return p;
}

// Forward-declare external definitions with clang 19/22's exact mangled names
// for one additional namespace template, defined here via asm label and called
// by taking its address in the primary TU.
int ext_sym_impl(int x) __asm__("_ZN3Ext1fIiNS_UlvE0_EEEiT_");
int ext_sym_impl(int x) { return x + 100; }
