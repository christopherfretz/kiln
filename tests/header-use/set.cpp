// A program that uses <set> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 2 2 2
#include <cstdio>
#include <set>
int main() {
  std::set<int> s{3, 1, 2};
  auto q = s.lower_bound(2);
  std::multiset<int> m{1, 1};
  s.merge(m);
  std::erase_if(s, [](int i) { return i == 3; });
  printf("%d %zu %zu %zu\n", *q, m.count(1), s.size(), m.size());
}
