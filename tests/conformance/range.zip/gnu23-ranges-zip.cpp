// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-zip.stdout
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
  auto pr = [](auto &&x) {
    for (auto &&e : x)
      printf("%d ", (int)e);
    puts("");
  };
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
  pr(v::zip_transform(std::plus<>(), ca, ca));
  pr(v::zip_transform([](int x, int y, int z) { return x + y + z; }, a, a, a) | v::reverse);
  for (auto [p, q, s] : ca | v::adjacent<3>)
    t += p * q + s;
  pr(ca | v::adjacent_transform<2>(std::multiplies<>()));
  pr(ca | v::pairwise_transform(std::minus<>()));
  printf("%d %zu\n", t, r::size(ca | v::pairwise));
  for (auto [x, y] : v::cartesian_product(ca, l) | v::reverse)
    t += x - y;
  auto c = v::cartesian_product(ca, ca, v::iota(0, 3));
  printf("%d %zu %d\n", t, c.size(), std::get<2>(c[4]));
  auto e = v::zip();
  printf("%d\n", (int)e.empty());
}
