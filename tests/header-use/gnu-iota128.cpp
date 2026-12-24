// A program that uses <ranges> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 10
//@ stdout: 16
#include <cstdio>
#include <ranges>

int main() {
  int n = 0;
  for (auto x : std::views::iota((__int128)1, (__int128)5))
    n += (int)x;
  printf("%d\n", n);
  using D = std::ranges::range_difference_t<std::ranges::iota_view<long long, long long>>;
  printf("%zu\n", sizeof(D));
}
