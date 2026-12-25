// A program that uses <random> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 1
#include <cstdio>
#include <random>

int main() {
  std::mt19937_64 m(7);
  std::uniform_int_distribution<__int128> d(0, ((__int128)1) << 80);
  printf("%d\n", (int)(d(m) >= 0));
}
