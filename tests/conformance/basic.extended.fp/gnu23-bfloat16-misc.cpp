// A program that uses std::bfloat16_t in <complex>, <atomic>, <numbers> and other headers, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout: -1.09 5 5.12 26.2
//@ stdout: 1
//@ stdout: 1 1
//@ stdout: 3.14062 1.75
//@ stdout: 1.5 211
//@ stdout: 3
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
using F = std::bfloat16_t;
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
  std::stringstream s;
  s << x << " " << (F)2;
  F y;
  s >> y;
  std::cout << y << " " << sizeof(F)
            << (int)std::is_floating_point_v<F> << (int)std::is_arithmetic_v<F> << "\n";
  std::cout << std::plus<F>()(x, y) << "\n";
}
