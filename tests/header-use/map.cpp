// A program that uses <map> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5 2 2 0
//@ stdout: 1
#include <cstdio>
#include <map>
#include <string>
#include <string_view>
int main() {
  std::map<std::string, int, std::less<>> m{{"a", 1}, {"b", 2}};
  m.try_emplace("c", 3);
  m.insert_or_assign("a", 5);
  auto n = m.extract("b");
  n.key() = "z";
  m.insert(std::move(n));
  auto it = m.find(std::string_view("z"));
  std::multimap<int, int> mm{{1, 2}, {1, 3}};
  auto [b, e] = mm.equal_range(1);
  printf("%d %d %ld %d\n", m["a"], it->second, (long)std::distance(b, e), (int)m.contains("q"));
  std::map c(m);
  printf("%d\n", (int)(c == m));
}
