// A program that uses <span> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 8 2 3
#include <cstdio>
#include <span>
int main() {
  int a[] = {1, 2, 3, 4};
  std::span<int, 4> s(a);
  auto t = s.subspan<1, 2>();
  auto b = std::as_bytes(t);
  std::span d(a, 3);
  printf("%d %zu %zu %d\n", t.back(), b.size(), d.last(2).size(), d[2]);
}
