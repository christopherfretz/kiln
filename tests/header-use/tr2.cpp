// A program that uses <tr2/bool_set> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ skip(clang): clang rejects <tr2/dynamic_bitset>: a call of a member that does not exist, in a template
//@ stdout: 1 2
#include <cstdio>
#include <tr2/bool_set>
#include <tr2/dynamic_bitset>
int main() {
  std::tr2::bool_set b(true);
  std::tr2::dynamic_bitset<> d(9, 5);
  printf("%d %zu\n", (int)certainly(b), d.count());
}
