// A program that uses <experimental/propagate_const> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5 1
#include <cstdio>
#include <experimental/propagate_const>
#include <memory>
int main() {
  namespace x = std::experimental;
  x::propagate_const<std::unique_ptr<int>> q(std::make_unique<int>(4));
  const auto &c = q;
  *q = 5;
  printf("%d %d\n", *c, (int)std::is_same_v<decltype(*c), const int &>);
}
