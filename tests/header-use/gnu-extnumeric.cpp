// A program that uses <ext/numeric_traits.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ requires: target-x86_64
//@ stdout: 127 1
//@ stdout: 3
#include <cstdio>
#include <ext/numeric_traits.h>
#include <ext/algorithm>
#include <ext/functional>
#include <vector>

int main() {
  printf("%d %d\n", __gnu_cxx::__numeric_traits<__int128>::__digits,
         (int)__gnu_cxx::__is_integer_nonstrict<__int128>::__value);
  int a[] = {1, 2, 3};
  std::vector<int> v(3);
  __gnu_cxx::copy_n(a, 3, v.begin());
  printf("%d\n", v[2]);
}
