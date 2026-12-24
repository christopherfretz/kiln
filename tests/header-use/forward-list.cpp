// A program that uses <forward_list> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 3
#include <cstdio>
#include <forward_list>
int main() {
  std::forward_list<int> f{3, 1, 2};
  f.sort();
  f.insert_after(f.before_begin(), 9);
  f.reverse();
  f.unique();
  std::erase(f, 9);
  f.merge(std::forward_list<int>{});
  printf("%d %ld\n", f.front(), (long)std::distance(f.begin(), f.end()));
}
