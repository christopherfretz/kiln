// A program that uses <algorithm> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/algo-classic.stdout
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
  printf("%d %d %d %d %d\n", a[0], a[1], b[0], b[1], b[2]);
  std::vector<int> c{2, 5, 9, 1, 3, 8};
  std::inplace_merge(c.begin(), c.begin() + 3, c.end());
  for (int i : c)
    printf("%d ", i);
  puts("");
  std::mt19937 g(3);
  std::shuffle(a.begin(), a.end(), g);
  for (int i : a)
    printf("%d ", i);
  puts("");
  std::sort_heap((std::make_heap(a.begin(), a.end()), a.begin()), a.end());
  for (int i : a)
    printf("%d ", i);
  auto e = std::set_difference(a.begin(), a.end(), b.begin(), b.begin() + 2, b.begin() + 2);
  printf("%d\n", (int)(e - b.begin()));
  std::rotate_copy(a.begin(), a.begin() + 2, a.end(), b.begin());
  std::reverse(b.begin(), b.end());
  for (int i : b)
    printf("%d ", i);
  puts("");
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
  printf("%d ", o[5]);
  std::transform_exclusive_scan(a.begin(), a.end(), o, 0, std::plus<>(), std::negate<>());
  printf("%d\n", o[5]);
  std::vector<int> d{7, 1, 6, 6, 3, 4};
  printf("%d ", (int)(std::search_n(d.begin(), d.end(), 2, 6) - d.begin()));
  printf("%d ", (int)(std::is_sorted_until(d.begin(), d.end()) - d.begin()));
  std::stable_partition(d.begin(), d.end(), [](int i) { return i % 2; });
  for (int i : d)
    printf("%d ", i);
  std::nth_element(d.begin(), d.begin() + 2, d.end());
  printf("%d\n", d[2]);
}
