// A program that uses <array> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 3 1 3
#include <cstdio>
#include <array>
#include <compare>
int main() {
  std::array a{3, 1, 2};
  auto b = std::to_array({1, 2});
  auto [x, y] = b;
  printf("%d %d %d %d\n", std::get<0>(a), x + y, (int)(a <=> a == 0), (int)a.size());
}
