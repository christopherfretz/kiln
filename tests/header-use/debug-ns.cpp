// A program that uses <debug/vector> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 1 1 1 3 abc 1 2 2 2
#include <cstdio>
#include <debug/vector>
#include <debug/map>
#include <debug/set>
#include <debug/list>
#include <debug/deque>
#include <debug/string>
#include <debug/unordered_map>
#include <debug/unordered_set>
#include <debug/bitset>
#include <debug/forward_list>
int main() {
  __gnu_debug::vector<int> v{3, 1};
  v.push_back(2);
  __gnu_debug::map<int, int> m;
  m[1] = 2;
  __gnu_debug::set<int> s{1};
  __gnu_debug::list<int> l{1, 2};
  l.splice(l.end(), l, l.begin());
  __gnu_debug::deque<int> d(3);
  __gnu_debug::string t("ab");
  t += "c";
  __gnu_debug::unordered_map<int, int> u;
  u[1] = 1;
  __gnu_debug::unordered_multiset<int> w{1, 1};
  __gnu_debug::bitset<4> b(5);
  __gnu_debug::forward_list<int> f{1};
  f.push_front(2);
  auto i = v.begin();
  i += 2;
  printf("%d %zu %zu %d %zu %s %zu %zu %zu %d\n", *i, m.size(), s.size(), l.back(), d.size(),
         t.c_str(), u.size(), w.size(), b.count(), f.front());
}
