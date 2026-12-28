// A program that uses <stdfloat> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ skip(clang): clang has no extended floating-point types (std::float16_t and the others)
//@ stdout: 16
#include <cstdio>
#include <stdfloat>
#include <type_traits>

int main() {
  static_assert(!std::is_same_v<std::float32_t, float>);
  static_assert(!std::is_same_v<std::float64_t, double>);
  static_assert(std::is_floating_point_v<std::bfloat16_t>);
  static_assert(std::is_same_v<decltype(1.0f32 + 1.0f), std::float32_t>);
  printf("%zu\n", sizeof(std::float128_t));
}
