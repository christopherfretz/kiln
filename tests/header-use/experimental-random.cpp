// A program that uses <experimental/random> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1
#include <cstdio>
#include <experimental/random>
int main() {
  namespace x = std::experimental;
  x::reseed(3);
  int a = x::randint(1, 6);
  x::reseed(3);
  printf("%d\n", a == x::randint(1, 6));
}
