// A program that uses <sstream> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: abc  6
#include <cstdio>
#include <sstream>
int main() {
  std::stringstream s;
  s << "1 2.5 abc";
  int i;
  double d;
  std::string t;
  s >> i >> d >> t;
  std::ostringstream o(std::string("x"), std::ios::ate);
  o << i << ' ' << d;
  printf("%s %s %zu\n", t.c_str(), o.view().data(), std::move(o).str().size());
}
