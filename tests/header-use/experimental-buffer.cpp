// A program that uses <experimental/buffer> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 4 8 3
#include <cstdio>
#include <experimental/buffer>
#include <string>
int main() {
  namespace n = std::experimental::net;
  char d[8];
  auto b = n::buffer(d);
  size_t k = n::buffer_copy(b, n::buffer("abcd", 4));
  std::string s;
  auto y = n::dynamic_buffer(s);
  y.prepare(3);
  y.commit(3);
  printf("%zu %zu %zu\n", k, b.size(), y.size());
}
