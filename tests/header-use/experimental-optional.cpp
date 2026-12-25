// A program that uses <experimental/optional> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 s 8 1
#include <cstdio>
#include <experimental/optional>
#include <string>
int main() {
  namespace x = std::experimental;
  x::optional<int> o;
  o.emplace(3);
  auto q = x::make_optional(std::string("s"));
  x::optional<int> e = x::nullopt;
  printf("%d %s %d %d\n", *o, q->c_str(), e.value_or(8), o > e);
}
