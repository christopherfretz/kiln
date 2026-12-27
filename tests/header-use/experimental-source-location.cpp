// A program that uses <experimental/source_location> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 10 main
#include <cstdio>
#include <experimental/source_location>
int main() {
  namespace x = std::experimental;
  auto l = x::source_location::current();
  printf("%d %s\n", (int)l.line(), l.function_name());
}
