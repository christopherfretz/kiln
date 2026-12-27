// A program that uses <experimental/iterator> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1, 2, 3
#include <cstdio>
#include <experimental/iterator>
#include <sstream>
#include <algorithm>
int main() {
  namespace x = std::experimental;
  std::ostringstream o;
  int a[] = {1, 2, 3};
  std::copy(a, a + 3, x::make_ostream_joiner(o, ", "));
  puts(o.str().c_str());
}
