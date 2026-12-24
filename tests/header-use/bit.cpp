// A program that uses <bit> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 31 44332211 8 2
#include <cstdio>
#include <bit>
int main() {
  printf("%d %d %x %d %g\n", std::popcount(7u), std::countl_zero(1u), std::byteswap(0x11223344),
         (int)std::bit_ceil(5u), std::bit_cast<float>(0x40000000));
}
