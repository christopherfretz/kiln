// A program that uses <memory_resource> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1
#include <cstdio>
#include <memory_resource>
#include <vector>
#include <string>

int main() {
  char b[1000];
  std::pmr::monotonic_buffer_resource r(b, 1000);
  std::pmr::vector<std::pmr::string> v(&r);
  v.emplace_back("x");
  printf("%zu\n", v.size());
}
