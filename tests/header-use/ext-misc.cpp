// A program that uses <ext/pool_allocator.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1234 3 3
#include <cstdio>
#include <ext/pool_allocator.h>
#include <ext/mt_allocator.h>
#include <ext/malloc_allocator.h>
#include <ext/bitmap_allocator.h>
#include <ext/vstring.h>
#include <ext/rope>
#include <ext/slist>
#include <vector>
int main() {
  __gnu_cxx::__pool_alloc<int> a;
  int *q = a.allocate(2);
  a.deallocate(q, 2);
  std::vector<int, __gnu_cxx::__mt_alloc<int>> v{1};
  std::vector<int, __gnu_cxx::malloc_allocator<int>> w{2};
  std::vector<int, __gnu_cxx::bitmap_allocator<int>> y{3};
  __gnu_cxx::__vstring s("abc");
  __gnu_cxx::rope<char> r("hi");
  r.append('!');
  __gnu_cxx::slist<int> l;
  l.push_front(4);
  printf("%d%d%d%d %zu %zu\n", v[0], w[0], y[0], l.front(), s.size(), (size_t)r.size());
}
