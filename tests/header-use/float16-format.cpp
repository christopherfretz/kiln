// A program that uses <format> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout: 1.100 1.099609e+00 1.198p+0          1.1 +1.10 1.09961 00001.10
//@ stdout: -1.0996 10000
//@ stdout: 1
//@ stdout: 4
#include <cstdio>
#include <format>
#include <stdfloat>
#include <string>
using F = std::float16_t;
int main() {
  volatile double h = 1.1;
  F x = (F)h;
  puts(std::format("{:.3f} {:e} {:a} {:>12.2g} {:+.2f} {:#g} {:08.2f}", x, x, x, x, x, x, x)
           .c_str());
  puts(std::format("{:.4f} {}", -x, (F)1e4).c_str());
  // The shortest digits of `{}` depend on the library version (it converts through float); they
  // must read back.
  printf("%d\n", (int)((F)std::stof(std::format("{}", x)) == x));
  auto w = std::format(L"{:.2f}", x);
  printf("%zu\n", w.size());
}
