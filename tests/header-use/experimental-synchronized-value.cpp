// A program that uses <experimental/synchronized_value> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5
#include <cstdio>
#include <experimental/synchronized_value>
int main() {
  namespace x = std::experimental;
  x::synchronized_value<int> a(2), b(3);
  int r = x::apply(
      [](int &p, int &q) {
        p += q;
        return p;
      },
      a, b);
  printf("%d\n", r);
}
