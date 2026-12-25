// A program that uses <experimental/memory> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 4 1 6 1
#include <cstdio>
#include <experimental/memory>
int main() {
  namespace x = std::experimental;
  int i = 4;
  x::observer_ptr<int> q(&i);
  auto r = x::make_observer(&i);
  x::shared_ptr<int[]> s(new int[2]{5, 6});
  x::weak_ptr<int[]> w = s;
  printf("%d %d %d %ld\n", *q, q == r, s[1], w.use_count());
}
