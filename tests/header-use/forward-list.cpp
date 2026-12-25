// A program that uses <forward_list> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/forward-list.stdout
#include <cstdio>
#include <forward_list>
int main() {
  std::forward_list<int> f{3, 1, 2, 1};
  auto pr = [&f] {
    for (int i : f)
      printf("%d ", i);
    puts("");
  };
  f.sort();
  f.unique();
  f.insert_after(f.before_begin(), 9);
  f.reverse();
  pr();
  std::erase(f, 9);
  f.reverse();
  f.merge(std::forward_list<int>{0, 2, 5});
  pr();
  printf("%d %ld\n", f.front(), (long)std::distance(f.begin(), f.end()));
}
