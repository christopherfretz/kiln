// A program that uses <experimental/functional> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 5 1
#include <cstdio>
#include <experimental/functional>
int main() {
  namespace x = std::experimental;
  auto n = x::not_fn([](int i) { return i > 1; });
  auto b = std::bind([](int a, int c) { return a - c; }, std::placeholders::_1, 2);
  printf("%d %d %d\n", n(1), b(7), (int)x::is_bind_expression_v<decltype(b)>);
}
