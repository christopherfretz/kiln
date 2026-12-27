// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-misc.stdout
#include <cstdio>
#include <ranges>
#include <vector>
#include <string>
#include <iterator>
#include <algorithm>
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
  pr(v::repeat(3, 2));
  pr(v::repeat(1) | v::take(3));
  pr(v::single(4));
  pr(v::empty<int>);
  pr(v::counted(a.begin() + 1, 2));
  pr(v::iota(3) | v::take_while([](int i) { return i < 6; }));
  pr(ca | v::drop_while([](int i) { return i < 4; }) | v::common);
  pr(ca | v::filter([](int i) { return i % 2; }) | v::reverse);
  pr(ca | v::as_rvalue);
  pr(a | v::as_const);
  pr(v::all(std::vector<int>{1, 2}) | v::drop(1));
  auto c = v::filter([](int i) { return i > 1; }) | v::transform([](int i) { return i * i; });
  pr(ca | c | v::take(2));
  r::subrange sb(a.begin() + 1, a.end() - 1);
  auto [b, e] = sb;
  printf("%ld %d %d\n", (long)(e - b), sb.front(), sb.back());
  printf("%d\n", (int)(*r::cbegin(a) + *r::crbegin(a)));
  auto t = ca | v::transform([](int i) { return i + .5; });
  printf("%g %g %zu\n", t[2], t.back(), t.size());
  int raw[] = {3, 4};
  printf("%zu %d\n", r::size(raw), *r::data(raw));
  static_assert(r::borrowed_range<std::string_view> && !r::borrowed_range<std::string> &&
                r::view<decltype(t)>);
  std::const_iterator<std::vector<int>::iterator> ci = a.begin();
  printf("%d\n", *ci);
  auto h = ca | v::take(3);
  printf("%d\n", (int)r::equal(h, v::iota(1, 4)));
}
