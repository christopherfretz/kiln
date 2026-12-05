// [expr.prim.lambda.closure], ODR (WP-4354): `lam<3>` instantiated inside
// `lam2<3>`'s parameter `decltype(lam<N>)` gets `linkonce_odr` linkage and the
// same mangled closure type across translation units.
//@ std: c++20
//@ expect: run
//@ unit: Inputs/inline-var-template-param-tu2.cpp
//@ stdout: 3 3 1 1 2 2
#include "Inputs/inline-var-template-param.h"
extern "C" int printf(const char *, ...);

int main() {
  int r1 = lam2<3>(lam<3>);
  int r2 = tu2_call();
  int same_lam = (&lam<3> == tu2_lam_addr()) ? 1 : 0;
  int same_lam2 = (&lam2<3> == tu2_lam2_addr()) ? 1 : 0;
  int k1 = k_addr_tag<decltype(lam<3>)>();
  int k2 = tu2_k_lam();
  int m1 = k_addr_tag<decltype(lam2<3>)>();
  int m2 = tu2_k_lam2();
  printf("%d %d %d %d %d %d\n", r1, r2, same_lam, same_lam2, k2, m2);
  return (r1 == 3 && r2 == 3 && same_lam == 1 && same_lam2 == 1 && k1 == 1 &&
          k2 == 2 && m1 == 1 && m2 == 2)
             ? 0
             : 1;
}
