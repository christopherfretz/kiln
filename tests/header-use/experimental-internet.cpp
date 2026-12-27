// A program that uses <experimental/internet> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 10.1.2.3 80 8
#include <cstdio>
#include <experimental/internet>
int main() {
  namespace n = std::experimental::net;
  std::error_code e;
  auto a = n::ip::make_address("10.1.2.3", e);
  n::ip::tcp::endpoint q(a, 80);
  auto s = n::ip::network_v4(a.to_v4(), 8);
  printf("%s %d %d\n", a.to_string().c_str(), q.port(), s.prefix_length());
}
