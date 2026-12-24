// A program that uses <compare> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 1
#include <cstdio>
#include <compare>
#include <type_traits>
int main() {
  struct S {
    int a;
    double b;
    auto operator<=>(const S &) const = default;
  };
  S x{1, 2}, y{1, 3};
  printf("%d %d %d\n", (int)(x < y), (int)(std::strong_order(1.0, 2.0) < 0),
         (int)std::is_same_v<std::compare_three_way_result_t<S>, std::partial_ordering>);
}
