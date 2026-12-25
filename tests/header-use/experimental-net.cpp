// A program that uses <experimental/net> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ skip(clang): clang rejects <experimental/socket>: a misspelled member (set_rbduf) in a template
//@ stdout: 1 1
//@ stdout: 1
//@ stdout: 80 127.0.0.1
#include <cstdio>
#include <experimental/net>
int main() {
  namespace n = std::experimental::net;
  n::io_context c;
  n::ip::tcp::socket s(c);
  std::error_code e;
  s.open(n::ip::tcp::v4(), e);
  printf("%d %d\n", (int)s.is_open(), (int)!e);
  n::ip::tcp::endpoint p(n::ip::address_v4::loopback(), 0);
  s.bind(p, e);
  printf("%d\n", (int)!e);
  s.close(e);
  n::ip::udp::endpoint u(n::ip::make_address("127.0.0.1"), 80);
  printf("%d %s\n", (int)u.port(), u.address().to_string().c_str());
}
