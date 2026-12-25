// A program that uses <experimental/tuple> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 12 2 0
#include <cstdio>
#include <experimental/tuple>
#include <experimental/system_error>
int main() {
  namespace x = std::experimental;
  printf("%d %d %d\n", x::apply([](int a, int b) { return a * b; }, std::make_tuple(3, 4)),
         (int)x::tuple_size_v<std::tuple<int, int>>, (int)x::is_error_code_enum_v<int>);
}
