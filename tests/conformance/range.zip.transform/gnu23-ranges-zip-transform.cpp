// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-zip-transform.stdout
#include <cstdio>
#include <ranges>
#include <vector>
#include <functional>
int main() {
  namespace v = std::views;
  std::vector<int> a{6, 5, 4, 0, 0, 0};
  const auto &ca = a;
  auto pr = [](auto &&x) {
    for (auto &&e : x)
      printf("%d ", (int)e);
    puts("");
  };
  pr(v::zip_transform(std::plus<>(), ca, ca));
  pr(v::zip_transform([](int x, int y, int z) { return x + y + z; }, a, a, a) | v::reverse);
}
