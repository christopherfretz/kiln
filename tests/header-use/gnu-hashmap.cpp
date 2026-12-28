// A program that uses <ext/hash_map> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 4 1
#include <cstdio>
#include <ext/hash_map>
#include <ext/hash_set>
#include <ext/rope>
#include <ext/slist>

int main() {
  __gnu_cxx::hash_map<int, int> m;
  m[1] = 2;
  __gnu_cxx::crope r("ab");
  r.append("cd");
  __gnu_cxx::slist<int> l;
  l.push_front(1);
  printf("%zu %zu %zu\n", m.size(), r.size(), l.size());
}
