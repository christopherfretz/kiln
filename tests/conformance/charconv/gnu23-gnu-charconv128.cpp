// A program that uses <charconv> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 633825300114114700748351602688
//@ stdout: 1
#include <cstdio>
#include <charconv>

int main() {
  char b[64];
  auto r = std::to_chars(b, b + 64, ((__int128)1) << 99);
  *r.ptr = 0;
  puts(b);
  __int128 v = 0;
  auto q = std::from_chars(b, r.ptr, v);
  printf("%d\n", (int)(q.ec == std::errc{} && v == ((__int128)1) << 99));
}
