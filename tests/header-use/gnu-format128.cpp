// A program that uses <format> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 1267650600228229401496703205376 ffffffffffffffffffffffffffffffff -5
#include <cstdio>
#include <format>
#include <string>

int main() {
  puts(
      std::format("{} {:x} {:+}", (__int128)1 << 100, (unsigned __int128)-1, (__int128)-5).c_str());
}
