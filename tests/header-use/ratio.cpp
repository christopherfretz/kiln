// A program that uses <ratio> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1/2 0
#include <cstdio>
#include <ratio>
int main() {
  using R = std::ratio_add<std::ratio<1, 3>, std::ratio<1, 6>>;
  printf("%d/%d %d\n", (int)R::num, (int)R::den, (int)std::ratio_less_v<std::milli, std::micro>);
}
