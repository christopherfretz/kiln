// A program that uses the containers in libstdc++'s debug mode, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 2 a 1 2
#define _GLIBCXX_DEBUG 1
#define _GLIBCXX_DEBUG_PEDANTIC 1
#define _GLIBCXX_CONCEPT_CHECKS 1
#include <cstdio>
#include <vector>
#include <map>
#include <string>
#include <list>
#include <unordered_map>
int main() {
  std::vector<int> v{1, 2};
  std::map<int, int> m{{1, 2}};
  std::string s = "a";
  std::list<int> l{1};
  std::unordered_map<int, int> u{{1, 2}};
  printf("%d %d %c %d %d\n", v[1], m[1], s[0], l.front(), u[1]);
}
