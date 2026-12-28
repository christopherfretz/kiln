// A program that uses <bitset> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 0101 3 5 1
#include <cstdio>
#include <bitset>
#include <string>
int main() {
  std::bitset<70> b("1011");
  b <<= 3;
  std::bitset<4> c(5);
  printf("%s %zu %lu %zu\n", c.to_string().c_str(), b.count(), c.to_ulong(),
         std::hash<std::bitset<4>>()(c) != 0 ? (size_t)1 : 0);
}
