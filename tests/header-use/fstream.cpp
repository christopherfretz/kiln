// A program that uses <fstream> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 12 ab 5 1
#include <cstdio>
#include <fstream>
#include <string>
#include <cstdlib>
#include <unistd.h>
int main() {
  char n[] = "fstream-XXXXXX";
  int fd = mkstemp(n);
  std::ofstream(n) << "12 ab\n";
  std::ifstream i(n);
  int k;
  std::string s;
  i >> k >> s;
  std::fstream q(n, std::ios::in | std::ios::binary);
  std::string l;
  std::getline(q, l);
  printf("%d %s %zu %d\n", k, s.c_str(), l.size(), fd > 0);
  std::remove(n);
}
