// A program that uses <limits> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout: 1 113 33 36 2 -16381 -4931 16384 4932 1 1 1
//@ stdout: 111111
//@ stdout: inf 3.3621e-4932 1.92593e-34
#include <cstdio>
#include <limits>
#include <stdfloat>
using F = std::float128_t;
int main() {
  using L = std::numeric_limits<F>;
  printf("%d %d %d %d %d %d %d %d %d %d %d %d\n", L::is_specialized, L::digits, L::digits10,
         L::max_digits10, L::radix, L::min_exponent, L::min_exponent10, L::max_exponent,
         L::max_exponent10, (int)L::is_iec559, (int)L::has_infinity, (int)L::round_style);
  printf("%d%d%d%d%d%d\n", (int)(L::max() > 1), (int)(L::lowest() == -L::max()),
         (int)(L::infinity() > L::max()), (int)(L::quiet_NaN() != L::quiet_NaN()),
         (int)(L::denorm_min() < L::min()), (int)(F(1) + L::epsilon() != F(1)));
  constexpr F m = L::max();
  printf("%Lg %Lg %Lg\n", (long double)m, (long double)L::min(), (long double)L::epsilon());
  (void)L::signaling_NaN();
}
