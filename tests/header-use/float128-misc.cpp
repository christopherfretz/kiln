// A program that uses std::float128_t in <complex>, <atomic>, <numbers> and other headers, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC -Wl,--no-as-needed,-latomic
//@ requires: target-x86_64
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout-file: Inputs/float128-misc.stdout
#include <cstdio>
#include <complex>
#include <atomic>
#include <compare>
#include <numbers>
#include <iostream>
#include <sstream>
#include <functional>
#include <numeric>
#include <stdfloat>
#include <type_traits>
using F = std::float128_t;
int main() {
  volatile double h = 1.5;
  F x = (F)h;
  std::complex<F> c(x, (F)2);
  c *= c;
  c = c / std::complex<F>(x) + std::exp(std::complex<F>(0, x));
  printf("%.3g %.3g %.3g %.3g\n", (double)c.real(), (double)c.imag(), (double)std::abs(c),
         (double)std::norm(c));
  std::atomic<F> a(x);
  a.fetch_add((F)1);
  a -= x;
  printf("%g\n", (double)a.load());
  printf("%d %d\n", (int)(std::strong_order(x, -x) > 0), (int)(std::weak_order(x, x) == 0));
  printf("%g %g\n", (double)std::numbers::pi_v<F>, (double)std::midpoint(x, (F)2));
  F y = x;
  std::cout << " " << sizeof(F)
            << (int)std::is_floating_point_v<F> << (int)std::is_arithmetic_v<F> << "\n";
  std::cout << (double)std::plus<F>()(x, y) << "\n";
}
