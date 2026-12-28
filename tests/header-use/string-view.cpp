// A program that uses <string_view> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 1
#include <cstdio>
#include <string_view>
int main() {
  using namespace std::literals;
  std::string_view s = "  ab "sv;
  s.remove_prefix(2);
  constexpr auto k = "xyz"sv.rfind('y');
  printf("%d %d %d\n", (int)s.find_last_not_of(' '), (int)k, (int)(s <=> "ab"sv > 0));
}
