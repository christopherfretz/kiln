// A program that uses <math.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1.41421 8 0 1 3
//@ stdout: 1 1 5
//@ stdout: 1
//@ stdout: 3 1 5
//@ stdout: 1
#include <cstdio>
#include <math.h>
#include <stdlib.h>
#include <fenv.h>
int main() {
  printf("%g %g %d %d %ld\n", sqrt(2.f), pow(2, 3), (int)isnan(0.0), (int)isfinite(1.f), abs(-3L));
  printf("%d %g %g\n", (int)signbit(-1.0), fabs(-1.5L) > 1 ? 1. : 0., hypot(3., 4));
  fesetround(FE_UPWARD);
  printf("%d\n", (int)(fegetround() == FE_UPWARD));
  fesetround(FE_TONEAREST);
  div_t q = div(7, 2);
  printf("%d %d %g\n", q.quot, q.rem, fma(1., 2.f, 3));
  printf("%d\n", (int)(fpclassify(1.0) == FP_NORMAL));
  fexcept_t x;
  fegetexceptflag(&x, FE_ALL_EXCEPT);
}
