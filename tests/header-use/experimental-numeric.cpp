// A program that uses <experimental/numeric> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 6 12
#include <cstdio>
#include <experimental/numeric>
int main() {
  namespace x = std::experimental;
  printf("%d %d\n", x::gcd(12, 18), x::lcm(4, 6));
}
