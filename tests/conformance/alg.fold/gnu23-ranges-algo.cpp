// A program that uses <algorithm> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-algo.stdout
#include <cstdio>
#include <algorithm>
#include <ranges>
#include <vector>
#include <numeric>
#include <string>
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
  printf("%d %d\n", (int)r::contains(a, 3), (int)r::contains_subrange(a, v::iota(2, 4)));
  printf("%d\n", (int)r::distance(r::find_last(a, 4)));
  printf("%d %d %d %d\n", r::fold_left(a, 0, std::plus<>()),
         *r::fold_left_first(a, std::multiplies<>()), r::fold_right(a, 0, std::minus<>()),
         *r::fold_right_last(a, std::minus<>()));
  r::iota(a, 4);
  pr(a);
  std::shift_left(a.begin(), a.end(), 2);
  std::shift_right(a.begin(), a.end(), 1);
  r::next_permutation(a);
  auto [x, y] = r::minmax_element(a);
  printf("%d %d\n", *x, *y);
  r::partition(a, [](int i) { return i > 5; });
  r::sort(a, r::greater{});
  r::make_heap(a);
  r::pop_heap(a);
  auto q = r::unique(a);
  a.erase(q.begin(), q.end());
  r::stable_sort(a);
  printf("%d %d\n", (int)r::binary_search(a, 7), (int)(r::upper_bound(a, 6) - a.begin()));
  std::vector<int> o;
  r::set_union(a, v::iota(0, 3), std::back_inserter(o));
  r::merge(a, o, std::back_inserter(o) = 0);
  r::replace_if(a, [](int i) { return i < 6; }, 0);
  r::remove(a, 0);
  r::inplace_merge(o, o.begin() + 1);
  r::copy_if(a, o.begin(), [](int i) { return i > 1; });
  std::vector<std::string> s{"bb", "a"};
  r::sort(s, {}, &std::string::size);
  puts(s[0].c_str());
  printf("%d %d\n", (int)r::is_permutation(a, a), r::clamp(9, 1, 5));
  auto f = r::fold_left_with_iter(a, 1L, std::plus<>());
  printf("%d\n", (int)(f.in == a.end()));
}
