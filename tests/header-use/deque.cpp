// A program that uses <deque> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 a 1
#include <cstdio>
#include <deque>
#include <string>
int main() {
  std::deque<std::string> d{"a", "b"};
  d.push_front("z");
  d.insert(d.begin() + 1, 3, "q");
  std::erase(d, "q");
  d.shrink_to_fit();
  printf("%zu %s %d\n", d.size(), d[1].c_str(), (int)(d > std::deque<std::string>{"a"}));
}
