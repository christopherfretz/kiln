// A program that uses <ccomplex> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5 1 202211
#include <cstdio>
#include <ccomplex>
#include <ciso646>
#include <cstdalign>
#include <cstdbool>
#include <ctgmath>
#include <version>
int main() {
  std::complex<double> z(1, 2);
  printf("%g %d %ld\n", std::norm(z), (int)(true and not false), (long)__cpp_lib_expected);
}
