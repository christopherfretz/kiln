// A program that uses <experimental/regex> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1
#include <cstdio>
#include <experimental/regex>
#include <experimental/string>
int main() {
  std::experimental::pmr::string s = "a12";
  std::experimental::pmr::smatch m;
  std::regex re("[0-9]+");
  int q = std::regex_search(s, m, re);
  printf("%d %ld\n", q, (long)m.position());
}
