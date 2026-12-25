// A program that uses <iostream> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 2.5 s 0
//@ stdout: 2
//@ stdout: 15
#include <cstdio>
#include <iostream>
#include <sstream>
#include <syncstream>
#include <spanstream>
#include <strstream>
#include <streambuf>
#include <ios>
#include <istream>
#include <ostream>
#include <iosfwd>
int main() {
  std::cout << 1 << " " << 2.5f << " " << "s" << " " << (void *)0 << std::endl;
  std::wostringstream w;
  w << L"x" << 3L;
  std::osyncstream(std::cout) << w.str().size() << "\n";
  std::ispanstream i(std::span<const char>("7 8", 3));
  int a, b;
  i >> a >> b;
  std::cout << a + b << "\n";
  std::cerr << "";
  std::strstreambuf z;
  std::ostream q(&z);
  q << 1;
}
