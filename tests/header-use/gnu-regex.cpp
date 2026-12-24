// A program that uses <regex> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu-regex.stdout
#include <cstdio>
#include <regex>
#include <string>

int main() {
  std::smatch m;
  std::string s("ab12cd");
  std::regex re("([a-z]+)(\\d+)");
  int r = std::regex_search(s, m, re);
  printf("%d %s %s\n", r, m[1].str().c_str(), m[2].str().c_str());
  puts(std::regex_replace(s, re, "<$2$1>").c_str());
  for (std::sregex_iterator i(s.begin(), s.end(), re), e; i != e; ++i)
    puts(i->str().c_str());
  for (std::sregex_token_iterator i(s.begin(), s.end(), re, -1), e; i != e; ++i)
    puts(i->str().c_str());
}
