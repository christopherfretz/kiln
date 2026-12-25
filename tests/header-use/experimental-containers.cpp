// A program that uses <experimental/vector> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 22111100
#include <cstdio>
#include <experimental/vector>
#include <experimental/string>
#include <experimental/list>
#include <experimental/forward_list>
#include <experimental/map>
#include <experimental/set>
#include <experimental/unordered_map>
#include <experimental/unordered_set>
int main() {
  namespace x = std::experimental;
  std::vector<int> v{1, 2, 3};
  x::erase(v, 2);
  std::string s = "abc";
  x::erase(s, 'a');
  std::list<int> l{1, 2};
  x::erase(l, 1);
  std::forward_list<int> f{1, 2};
  x::erase_if(f, [](int i) { return i > 1; });
  std::map<int, int> m{{1, 2}, {3, 4}};
  x::erase_if(m, [](auto &q) { return q.first == 1; });
  std::set<int> t{1, 2};
  x::erase_if(t, [](int i) { return i == 1; });
  std::unordered_map<int, int> um{{1, 2}};
  x::erase_if(um, [](auto &q) { return q.first == 1; });
  std::unordered_set<int> us{1};
  x::erase_if(us, [](int i) { return i == 1; });
  printf("%zu%zu%zu%d%zu%zu%zu%zu\n", v.size(), s.size(), l.size(), f.front(), m.size(), t.size(),
         um.size(), us.size());
}
