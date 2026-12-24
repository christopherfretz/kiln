// A program that uses <ext/stdio_filebuf.h> and snprintf, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: x
#include <cstdio>
#include <string>
#include <iostream>
#include <ext/stdio_filebuf.h>
int main() {
  std::string s;
  char *l = nullptr;
  printf("%d\n", (int)std::snprintf(nullptr, 0, "%s", "abc"));
  __gnu_cxx::stdio_filebuf<char> b(1, std::ios::out);
  std::ostream o(&b);
  o << "x" << std::endl;
  (void)l;
}
