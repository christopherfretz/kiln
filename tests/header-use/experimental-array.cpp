// A program that uses <experimental/array> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 5
#include <cstdio>
#include <experimental/array>
int main() {
  namespace x = std::experimental;
  constexpr auto a = x::make_array(1, 2, 3);
  int r[] = {4, 5};
  auto b = x::to_array(r);
  printf("%zu %d\n", a.size(), b[1]);
}
