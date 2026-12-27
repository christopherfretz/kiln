// A program that uses <experimental/timer> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1
#include <cstdio>
#include <experimental/timer>
#include <experimental/executor>
#include <experimental/io_context>
int main() {
  namespace n = std::experimental::net;
  n::io_context c;
  n::steady_timer t(c, std::chrono::milliseconds(1));
  int k = 0;
  t.async_wait([&](std::error_code e) { k = e ? 2 : 1; });
  c.run();
  printf("%d\n", k);
}
