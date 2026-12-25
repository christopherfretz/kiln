// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5 108 1
//@ stdout: 1
#include <cstdio>
#include <ranges>
#include <vector>
#include <list>
int main() {
  namespace v = std::views;
  std::vector<int> a{6, 5, 4, 0, 0, 0};
  const auto &ca = a;
  std::list<int> l{7, 8, 9};
  int t = 104;
  for (auto [x, y] : v::cartesian_product(ca, l) | v::reverse)
    t += x - y;
  auto c = v::cartesian_product(ca, ca, v::iota(0, 3));
  printf("%d %zu %d\n", t, c.size(), std::get<2>(c[4]));
  auto e = v::zip();
  printf("%d\n", (int)e.empty());
}
