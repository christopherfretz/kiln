// A program that uses <experimental/scope> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
//@ stdout: exit
//@ stdout: 3
//@ stdout: 3
#include <cstdio>
#include <experimental/scope>
int main() {
  namespace x = std::experimental;
  {
    x::scope_exit a([] { puts("exit"); });
    x::scope_success b([] { puts("ok"); });
    x::scope_fail c([] { puts("fail"); });
  }
  x::unique_resource u(3, [](int i) { printf("%d\n", i); });
  auto v = x::make_unique_resource_checked(-1, -1, [](int) { puts("no"); });
  printf("%d\n", u.get());
}
