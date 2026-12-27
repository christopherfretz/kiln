// A program that uses <ext/alloc_traits.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 3 81
//@ stdout: 11
//@ stdout: 1
//@ stdout: sync
//@ stdout: 2
//@ stdout: 5 8
#include <cstdio>
#include <ext/alloc_traits.h>
#include <ext/atomicity.h>
#include <ext/cast.h>
#include <ext/cmath>
#include <ext/concurrence.h>
#include <ext/debug_allocator.h>
#include <ext/enc_filebuf.h>
#include <ext/extptr_allocator.h>
#include <ext/iterator>
#include <ext/memory>
#include <ext/new_allocator.h>
#include <ext/numeric>
#include <ext/pod_char_traits.h>
#include <ext/pointer.h>
#include <ext/random>
#include <ext/rb_tree>
#include <ext/string_conversions.h>
#include <ext/throw_allocator.h>
#include <ext/typelist.h>
#include <ext/stdio_sync_filebuf.h>
#include <ext/codecvt_specializations.h>
#include <vector>
#include <ostream>
#include <random>
int main() {
  std::vector<int, __gnu_cxx::debug_allocator<std::allocator<int>>> d;
  d.push_back(1);
  std::vector<int, __gnu_cxx::new_allocator<int>> n(3);
  printf("%zu %zu %d\n", d.size(), n.size(), __gnu_cxx::power(3, 4));
  __gnu_cxx::sfmt19937 e(1);
  (void)e();
  __gnu_cxx::rice_distribution<> r;
  __gnu_cxx::beta_distribution<> b;
  __gnu_cxx::k_distribution<> k;
  __gnu_cxx::arcsine_distribution<> a;
  __gnu_cxx::hoyt_distribution<> h;
  __gnu_cxx::von_mises_distribution<> v;
  __gnu_cxx::uniform_on_sphere_distribution<3> u;
  std::mt19937 g;
  printf("%d%d\n", (int)(r(g) >= 0), (int)(b(g) <= 1));
  (void)k(g);
  (void)a(g);
  (void)h(g);
  (void)v(g);
  (void)u(g);
  __gnu_cxx::rb_tree<int, int, std::_Identity<int>, std::less<int>> t;
  t._M_insert_unique(3);
  printf("%zu\n", t.size());
  __gnu_cxx::stdio_sync_filebuf<char> f(stdout);
  fflush(stdout);
  std::ostream os(&f);
  os << "sync\n";
  os.flush();
  int c = 0;
  __gnu_cxx::__atomic_add_dispatch(&c, 2);
  printf("%d\n", c);
  __gnu_cxx::__mutex mx;
  {
    __gnu_cxx::__scoped_lock lk(mx);
  }
  int arr[2];
  __gnu_cxx::_Pointer_adapter<__gnu_cxx::_Std_pointer_impl<int>> pa(arr);
  *pa = 5;
  printf("%d %d\n", arr[0], (int)sizeof(pa));
}
