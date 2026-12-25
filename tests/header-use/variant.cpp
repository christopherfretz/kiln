// A program that uses <variant> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 3 1 2
//@ stdout: std::get: wrong index for variant
//@ stdout: 1 5
#include <cstdio>
#include <variant>
#include <string>
int main() {
  std::variant<int, std::string, double> v = "s";
  struct O {
    int operator()(int) const { return 1; }
    int operator()(const std::string &) const { return 2; }
    int operator()(double) const { return 3; }
  };
  int a = std::visit(O{}, v);
  v = 2.5;
  printf("%d %d %d %d\n", a, std::visit(O{}, v), (int)std::holds_alternative<double>(v),
         (int)v.index());
  try {
    (void)std::get<0>(v);
  } catch (std::bad_variant_access &e) {
    puts(e.what());
  }
  std::variant<std::monostate, int> x, y = 1;
  printf("%d %d\n", (int)(x < y),
         std::visit([](auto a, auto b) { return (int)(sizeof a + sizeof b); }, x, y));
}
