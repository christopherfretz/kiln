// A program that uses <experimental/memory_resource> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3
#include <cstdio>
#include <experimental/memory_resource>
#include <experimental/vector>
int main() {
  namespace r = std::experimental::pmr;
  std::experimental::pmr::vector<int> v(r::new_delete_resource());
  v.push_back(3);
  r::polymorphic_allocator<int> a;
  int *q = a.allocate(2);
  a.deallocate(q, 2);
  r::resource_adaptor<std::allocator<char>> ad;
  void *z = ad.allocate(8, 8);
  ad.deallocate(z, 8, 8);
  printf("%d\n", v[0]);
}
