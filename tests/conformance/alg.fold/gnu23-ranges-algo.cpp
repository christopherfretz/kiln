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
  a.erase(std::shift_left(a.begin(), a.end(), 2), a.end());
  *std::prev(std::shift_right(a.begin(), a.end(), 1)) = 9;
  r::next_permutation(a);
  pr(a);
  auto [x, y] = r::minmax_element(a);
  printf("%d %d\n", *x, *y);
  printf("%d\n", (int)r::size(r::partition(a, [](int i) { return i > 7; })));
  r::sort(a, r::greater{});
  pr(a);
  r::reverse(a);
  r::make_heap(a);
  r::pop_heap(a);
  pr(a);
  a.push_back(9);
  r::stable_sort(a);
  auto q = r::unique(a);
  printf("%d\n", (int)q.size());
  a.erase(q.begin(), q.end());
  pr(a);
  printf("%d %d\n", (int)r::binary_search(a, 7), (int)(r::upper_bound(a, 6) - a.begin()));
  std::vector<int> o, m;
  r::set_union(a, v::iota(0, 3), std::back_inserter(o));
  pr(o);
  r::merge(a, o, std::back_inserter(m));
  pr(m);
  o.insert(o.end(), a.begin(), a.end());
  r::inplace_merge(o, o.end() - a.size());
  printf("%d\n", (int)r::equal(o, m));
  r::replace_if(a, [](int i) { return i < 8; }, 0);
  pr(a);
  a.erase(r::remove(a, 0).begin(), a.end());
  auto c = r::copy_if(a, o.begin(), [](int i) { return i > 8; });
  printf("%d %d %d\n", (int)a.size(), (int)(c.out - o.begin()), o[0]);
  std::vector<std::string> s{"bb", "a"};
  r::sort(s, {}, &std::string::size);
  puts(s[0].c_str());
  printf("%d %d\n", (int)r::is_permutation(m, o), r::clamp(9, 1, 5));
  auto f = r::fold_left_with_iter(a, 1L, std::plus<>());
  printf("%d\n", (int)(f.in == a.end()));
}
