// A program that uses <tuple> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 3 2 7 1
//@ stdout: 3
#include <cstdio>
#include <tuple>
#include <utility>
int main() {
  auto t = std::tuple_cat(std::make_tuple(1, 2.5), std::tie("a"));
  auto s = std::make_from_tuple<std::pair<int, int>>(std::pair(1, 2));
  int a;
  std::tie(a, std::ignore) = std::pair(7, 8);
  printf("%d %zu %d %d %d\n", std::get<int>(t), std::tuple_size_v<decltype(t)>, s.second, a,
         (int)(std::tuple(1, 2) < std::tuple(1, 3)));
  std::apply([](auto... x) { printf("%zu\n", sizeof...(x)); }, t);
}
