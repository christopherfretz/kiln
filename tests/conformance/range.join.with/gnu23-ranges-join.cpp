// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-ranges-join.stdout
#include <cstdio>
#include <ranges>
#include <vector>
#include <string>
#include <map>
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
  std::vector<std::string> w{"ab", "", "c"};
  std::string o;
  for (char c : w | v::join)
    o += c;
  for (char c : w | v::join_with('-'))
    o += c;
  for (char c : w | v::join_with(std::string_view(", ")))
    o += c;
  puts(o.c_str());
  std::string s = "x,,yz";
  for (auto q : s | v::split(','))
    printf("[%s]", std::string(q.begin(), q.end()).c_str());
  for (auto q : s | v::lazy_split(',')) {
    int n = 0;
    for (char c : q)
      n += c;
    printf("%d ", n);
  }
  for (auto q : s | v::split(std::string_view(",,")))
    printf("%zu ", q.size());
  puts("");
  auto g = v::iota(1, 4) | v::transform([](int i) { return std::vector<int>(i, i); }) | v::join;
  for (int i : g)
    printf("%d", i);
  puts("");
  std::vector<std::vector<int>> n{{1, 2}, {}, {3}};
  pr(n | v::join | v::reverse);
  std::map<int, std::string> m{{1, "a"}, {2, "bb"}};
  pr(m | v::keys);
  for (auto &t : m | v::values)
    t += "!";
  for (auto &t : m | v::elements<1>)
    printf("%s ", t.c_str());
  puts("");
}
