// A program that uses <algorithm> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 2 3 5 8 9 6
//@ stdout: 1 1 1
//@ stdout: abc acb bac bca cab cba 0 3 1
//@ stdout: -17
//@ stdout: 0
#include <cstdio>
#include <algorithm>
#include <numeric>
#include <vector>
#include <random>
#include <string>
int main() {
  std::vector<int> a{5, 2, 8, 1, 9, 3}, b(6);
  std::partial_sort(a.begin(), a.begin() + 2, a.end());
  std::partial_sort_copy(a.begin(), a.end(), b.begin(), b.begin() + 3);
  std::inplace_merge(a.begin(), a.begin() + 2, a.end());
  std::mt19937 g(3);
  std::shuffle(a.begin(), a.end(), g);
  std::sort_heap((std::make_heap(a.begin(), a.end()), a.begin()), a.end());
  for (int i : a)
    printf("%d ", i);
  auto e = std::set_difference(a.begin(), a.end(), b.begin(), b.begin() + 2, b.begin() + 2);
  printf("%d\n", (int)(e - b.begin()));
  std::rotate_copy(a.begin(), a.begin() + 2, a.end(), b.begin());
  std::reverse(b.begin(), b.end());
  printf("%d %d %d\n", (int)std::lexicographical_compare(a.begin(), a.end(), b.begin(), b.end()),
         (int)(std::lexicographical_compare_three_way(a.begin(), a.end(), b.begin(), b.end()) < 0),
         (int)(std::adjacent_find(a.begin(), a.end()) == a.end()));
  std::string s = "abc";
  do
    printf("%s ", s.c_str());
  while (std::next_permutation(s.begin(), s.end()));
  std::generate_n(b.begin(), 3, [n = 0]() mutable { return n++; });
  std::swap_ranges(a.begin(), a.begin() + 2, b.begin());
  auto [m, n] = std::mismatch(a.begin(), a.end(), b.begin());
  printf("%d %d %d\n", (int)(m - a.begin()), std::clamp(4, 1, 3),
         (int)std::is_partitioned(a.begin(), a.end(), [](int i) { return i < 5; }));
  int o[6];
  std::inclusive_scan(a.begin(), a.end(), o, std::plus<>(), 1);
  std::transform_exclusive_scan(a.begin(), a.end(), o, 0, std::plus<>(), std::negate<>());
  printf("%d\n", o[5]);
  std::nth_element(a.begin(), a.begin() + 3, a.end());
  std::search_n(a.begin(), a.end(), 2, 1);
  std::stable_partition(a.begin(), a.end(), [](int i) { return i % 2; });
  printf("%d\n", (int)std::is_sorted_until(a.begin(), a.end())[0] * 0);
}
