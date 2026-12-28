// A program that uses <valarray> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 13.8919
#include <cstdio>
#include <valarray>

int main() {
  std::valarray<double> a{1, 2, 3};
  auto b = a * 2.0 + std::sin(a);
  printf("%.4f\n", std::valarray<double>(b).sum());
}
