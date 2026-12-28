// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-chunk.stdout
#include <cstdio>
#include <ranges>
#include <vector>
#include <forward_list>
#include <sstream>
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
  for (auto c : ca | v::chunk(4))
    pr(c);
  for (auto c : ca | v::chunk(4) | v::reverse)
    pr(c);
  std::istringstream in("1 2 3 4 5");
  for (auto c : v::istream<int>(in) | v::chunk(2)) {
    for (int i : c)
      printf("%d ", i);
    puts("|");
  }
  for (auto c : ca | v::slide(3))
    pr(c);
  std::forward_list<int> f{1, 2, 3};
  for (auto c : f | v::slide(2))
    pr(c);
  for (auto c : f | v::chunk(2))
    pr(c);
  std::vector<int> u{1, 2, 2, 1, 5, 6, 0};
  for (auto c : u | v::chunk_by(r::less_equal{}))
    pr(c);
  for (auto c : u | v::chunk_by(r::less_equal{}) | v::reverse)
    pr(c);
  pr(ca | v::stride(4));
  pr(ca | v::stride(4) | v::reverse);
  auto s = ca | v::stride(2);
  printf("%zu %d %ld\n", s.size(), s[1], (long)(s.end() - s.begin()));
  auto k = ca | v::chunk(4);
  printf("%zu %ld\n", k.size(), (long)(k.end() - k.begin()));
}
