// A program that uses <type_traits> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 1 1 1
#include <cstdio>
#include <type_traits>

int main() {
  printf("%d %d %d\n", std::is_floating_point_v<__float128>, std::is_arithmetic_v<__float128>,
         std::is_floating_point_v<_Float128>);
}
