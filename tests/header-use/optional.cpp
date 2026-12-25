// A program that uses <optional> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 3 1
//@ stdout: bad optional access
#include <cstdio>
#include <optional>
#include <string>
int main() {
  std::optional<std::string> o = "x";
  auto q = o.transform([](auto &s) { return s.size(); }).and_then([](size_t n) {
    return std::optional(n + 1);
  });
  std::optional<int> e;
  printf("%zu %d %d\n", *q, e.value_or(3), (int)(e < std::optional(1)));
  try {
    (void)e.value();
  } catch (std::bad_optional_access &x) {
    puts(x.what());
  }
}
