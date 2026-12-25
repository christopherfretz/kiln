// A program that uses <experimental/socket> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ skip(clang): clang rejects <experimental/socket>: a misspelled member (set_rbduf) in a template
//@ stdout: endpoint not found
//@ stdout: 1
//@ stdout: 4
#include <cstdio>
#include <experimental/socket>
#include <experimental/netfwd>
#include <experimental/buffer>
int main() {
  namespace n = std::experimental::net;
  std::error_code e = n::make_error_code(n::socket_errc::not_found);
  printf("%s\n", e.message().c_str());
  n::socket_base::reuse_address r(true);
  printf("%d\n", (int)r.value());
  char b[4];
  auto m = n::buffer(b);
  printf("%zu\n", n::buffer_size(m));
}
