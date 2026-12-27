// A program that uses <cstdlib> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 7 7 3
#include <cstdio>
#include <cstdlib>
#include <cmath>

int main() {
  printf("%d %d %d\n", (int)std::abs((__int128)-7), (int)std::abs((__float128)-7.5), (int)abs(-3));
}
