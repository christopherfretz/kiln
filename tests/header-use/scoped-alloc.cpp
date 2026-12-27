// A program that uses <scoped_allocator> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3
#include <cstdio>
#include <scoped_allocator>
#include <vector>
int main() {
  typedef std::scoped_allocator_adaptor<std::allocator<std::vector<int>>> A;
  std::vector<std::vector<int>, A> v;
  v.emplace_back(3, 1);
  printf("%zu\n", v[0].size());
}
