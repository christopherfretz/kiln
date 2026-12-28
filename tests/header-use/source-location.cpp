// A program that uses <source_location> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 15 int main()
//@ stdout: 1
//@ stdout: [] 0
#include <cstdio>
#include <source_location>
int main() {
  auto f = [](std::source_location l = std::source_location::current()) {
    printf("%u %s\n", l.line(), l.function_name());
    return l.column() > 0;
  };
  printf("%d\n", (int)f());
  constexpr auto k = std::source_location::current();
  static_assert(k.line() > 0);
  std::source_location e;
  printf("[%s] %u\n", e.file_name(), e.line());
}
