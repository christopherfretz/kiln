// A program that uses <unordered_map> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 2 3 1
#include <cstdio>
#include <unordered_map>
#include <unordered_set>
#include <string>
int main() {
  std::unordered_map<std::string, int> m{{"a", 1}};
  m["b"] = 2;
  m.reserve(50);
  auto n = m.extract("a");
  std::unordered_multimap<int, int> mm{{1, 1}, {1, 2}};
  std::unordered_multiset<int> ms{1, 1, 2};
  std::unordered_set<int> s{1, 2};
  s.merge(ms);
  printf("%d %zu %zu %zu %d\n", n.mapped(), m.size(), mm.count(1), ms.size(),
         (int)(s == std::unordered_set<int>{2, 1}));
}
