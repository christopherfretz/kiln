// A program that uses <format> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout: 1.1000000000000000888178419700125232 1.100 1.100000e+00 1.199999999999ap+0          1.1 +1.1000000000000000888178419700125232 1.10000 00001.10
//@ stdout: -1.1000000000000000888178419700125232 10000
//@ stdout: 4
#include <cstdio>
#include <format>
#include <stdfloat>
#include <string>
using F = std::float128_t;
int main() {
  volatile double h = 1.1;
  F x = (F)h;
  puts(std::format("{} {:.3f} {:e} {:a} {:>12.2g} {:+} {:#g} {:08.2f}", x, x, x, x, x, x, x, x)
           .c_str());
  puts(std::format("{} {}", -x, (F)1e4).c_str());
  auto w = std::format(L"{:.2f}", x);
  printf("%zu\n", w.size());
}
