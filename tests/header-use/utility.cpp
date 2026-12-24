// A program that uses <utility> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 5 1 0
//@ stdout: 10
//@ stdout: 3 1
#include <cstdio>
#include <utility>
int main() {
  auto q = std::pair(1, "x");
  int a = 1;
  int b = std::exchange(a, 5);
  printf("%d %d %d %d %d\n", q.first, b, a, (int)std::cmp_less(-1, 1u),
         (int)std::in_range<signed char>(300));
  []<int... I>(std::integer_sequence<int, I...>) {
    printf("%d\n", (I + ...));
  }(std::make_integer_sequence<int, 5>());
  enum class E { q = 3 };
  printf("%d %d\n", std::to_underlying(E::q),
         (int)std::is_const_v<std::remove_reference_t<decltype(std::as_const(a))>>);
}
