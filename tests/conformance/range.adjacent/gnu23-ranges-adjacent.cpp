// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-adjacent.stdout
#include <cstdio>
#include <ranges>
#include <vector>
#include <functional>
int main() {
  namespace v = std::views;
  namespace r = std::ranges;
  std::vector<int> a{6, 5, 4, 0, 0, 0};
  const auto &ca = a;
  auto pr = [](auto &&x) {
    for (auto &&e : x)
      printf("%d ", (int)e);
    puts("");
  };
  int t = 50;
  for (auto [p, q, s] : ca | v::adjacent<3>)
    t += p * q + s;
  pr(ca | v::adjacent_transform<2>(std::multiplies<>()));
  pr(ca | v::pairwise_transform(std::minus<>()));
  printf("%d %zu\n", t, r::size(ca | v::pairwise));
}
