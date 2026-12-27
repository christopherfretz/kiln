// A program that uses <tgmath.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 0 1 1
//@ stdout: 0 1
#include <cstdio>
#include <tgmath.h>
#include <complex.h>
int main() {
  printf("%g %g %g\n", sin(0.f), (double)exp(0.L), real(std::complex<double>(1, 2)));
  std::complex<float> z = sqrt(std::complex<float>(-1, 0));
  printf("%g %g\n", (double)z.real(), (double)z.imag());
}
