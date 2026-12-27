// A program that uses <numeric> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 10 10 16 30 6 2
//@ stdout: 8
#include <cstdio>
#include <numeric>
int main() {
  int a[] = {1, 2, 3, 4};
  int o[4];
  std::exclusive_scan(a, a + 4, o, 10);
  printf("%d %d %d %d %d %d\n", std::accumulate(a, a + 4, 0), std::reduce(a, a + 4), o[3],
         std::transform_reduce(a, a + 4, a, 0), std::gcd(12, 18), std::midpoint(1, 4));
  std::partial_sum(a, a + 4, o);
  std::adjacent_difference(a, a + 4, o);
  std::iota(a, a + 4, 5);
  printf("%d\n", a[3]);
}
