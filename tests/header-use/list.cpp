// A program that uses <list> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 9
#include <cstdio>
#include <list>
int main() {
  std::list<int> l{3, 1, 2}, m{0, 9};
  l.sort();
  m.merge(l);
  m.splice(m.begin(), l);
  m.remove_if([](int i) { return i == 2; });
  std::erase(m, 1);
  printf("%zu %d\n", m.size(), m.back());
}
