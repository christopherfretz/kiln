// A program that uses <algorithm> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 5 2 15 1
#include <cstdio>
#include <algorithm>
#include <vector>
#include <functional>
int main() {
  std::vector<int> v{3, 1, 2, 5, 4};
  std::sort(v.begin(), v.end(), std::greater<>());
  std::ranges::sort(v, {}, [](int i) { return -i; });
  std::ranges::nth_element(v, v.begin() + 2);
  auto [a, b] = std::ranges::minmax(v);
  std::stable_sort(v.begin(), v.end());
  std::ranges::rotate(v, v.begin() + 1);
  auto r = std::ranges::fold_left(v, 0, std::plus<>());
  printf("%d %d %d %d %d\n", a, b, v[0], r, (int)std::ranges::contains(v, 4));
}
