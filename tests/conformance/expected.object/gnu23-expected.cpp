// A program that uses <expected> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 0 e 3 xxx 4
//@ stdout: 0110
//@ stdout: xxx|bad access to std::expected without expected value
//@ stdout: 5
//@ stdout: 4
//@ stdout: 7 vv vv
//@ stdout: 3 -1
#include <cstdio>
#include <expected>
#include <string>
#include <memory>
#include <type_traits>
int main() {
  using E = std::expected<int, std::string>;
  E a = 3, b = std::unexpected("e"), c{std::in_place, 4}, d(std::unexpect, 3, 'x');
  swap(a, b);
  printf("%d %s %d %s %d\n", (int)a.has_value(), a.error().c_str(), *b, d.error().c_str(),
         c.value());
  a = c;
  b = d;
  a.emplace(9);
  std::swap(a, d);
  printf("%d%d%d%d\n", (int)(a == d), (int)(d == 9),
         (int)(b == std::unexpected(std::string("xxx"))), (int)(a != b));
  try {
    (void)b.value();
  } catch (std::bad_expected_access<std::string> &e) {
    printf("%s|%s\n", e.error().c_str(), e.what());
  }
  std::expected<std::unique_ptr<int>, int> m(std::make_unique<int>(5));
  auto n = std::move(m).transform([](std::unique_ptr<int> q) { return *q; });
  printf("%d\n", n.value_or(0));
  auto t = b.transform_error([](std::string s) {
              return s.size();
            }).or_else([](size_t n) -> std::expected<int, size_t> { return (int)n + 1; });
  printf("%d\n", *t);
  std::expected<void, std::string> v;
  auto w = v.and_then([]() -> std::expected<long, std::string> { return 7L; });
  v = std::unexpected("vv");
  printf("%ld %s %s\n", *w, v.error().c_str(), v.error_or("no").c_str());
  v.emplace();
  v.value();
  constexpr auto f = [](int i) -> std::expected<int, char> {
    if (i < 0)
      return std::unexpected('n');
    return i * 2;
  };
  static_assert(*f(4) == 8 && f(-1).error() == 'n');
  static_assert(std::is_trivially_destructible_v<std::expected<int, int>>);
  std::expected<long, int> g = std::expected<int, int>(3);
  printf("%ld %d\n", *g, g.error_or(-1));
}
