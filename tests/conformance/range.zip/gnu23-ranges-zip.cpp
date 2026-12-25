// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 50 3
//@ stdout: 0 6
//@ stdout: 6 5 4 0 0 0
#include <cstdio>
#include <ranges>
#include <vector>
#include <list>
#include <algorithm>
#include <functional>
int main() {
  namespace v = std::views;
  namespace r = std::ranges;
  std::vector<int> a{1, 2, 3, 4, 5, 6};
  const auto &ca = a;
  std::list<int> l{7, 8, 9};
  auto z = v::zip(a, l);
  static_assert(r::bidirectional_range<decltype(z)>);
  int t = 0;
  for (auto &&[x, y] : z) {
    t += x * y;
    x = 0;
  }
  printf("%d %zu\n", t, r::size(z));
  auto y = v::zip(a, ca);
  printf("%d %ld\n", std::get<0>(y[2]), (long)(y.end() - y.begin()));
  r::sort(v::zip(a, a), std::greater<>(), [](auto &&q) { return std::get<0>(q); });
  printf("%d %d %d %d %d %d\n", a[0], a[1], a[2], a[3], a[4], a[5]);
}
