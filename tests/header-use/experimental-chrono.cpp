// A program that uses <experimental/chrono> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1
#include <cstdio>
#include <experimental/chrono>
#include <experimental/ratio>
int main() {
  namespace x = std::experimental;
  printf("%d %d\n", (int)std::chrono::experimental::treat_as_floating_point_v<double>,
         (int)x::ratio_equal_v<std::ratio<1, 2>, std::ratio<2, 4>>);
}
