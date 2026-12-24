// A program that uses <experimental/string_view> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 3 1
//@ stdout: 1
#include <cstdio>
#include <experimental/string_view>
int main() {
  std::experimental::string_view s = "hello";
  using namespace std::experimental::literals;
  printf("%d %zu %d\n", (int)s.find("l"), "abc"sv.size(), s.substr(1) > "a"sv);
  printf("%d\n", std::hash<std::experimental::string_view>()(s) ==
                     std::hash<std::experimental::string_view>()("hello"));
}
