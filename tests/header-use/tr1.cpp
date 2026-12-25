// A program that uses <tr1/memory> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 2 2 2 7 1
#include <cstdio>
#include <tr1/memory>
#include <tr1/unordered_map>
#include <tr1/array>
#include <tr1/tuple>
#include <tr1/functional>
#include <tr1/random>
#include <functional>
int main() {
  std::tr1::shared_ptr<int> s(new int(3));
  std::tr1::unordered_map<int, int> m;
  m[1] = 2;
  std::tr1::array<int, 2> a = {{1, 2}};
  std::tr1::tuple<int, int> t(1, 2);
  std::tr1::function<int(int)> f = std::tr1::bind(std::plus<int>(), std::tr1::placeholders::_1, 3);
  std::tr1::mt19937 g;
  printf("%d %d %d %d %d %d\n", *s, m[1], a[1], std::tr1::get<1>(t), f(4), (int)(g() != 0));
}
