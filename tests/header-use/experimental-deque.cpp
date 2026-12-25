// A program that uses <experimental/deque> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1
#include <cstdio>
#include <experimental/deque>
int main() {
  std::experimental::pmr::deque<int> d{1, 2, 3};
  std::experimental::erase_if(d, [](int i) { return i == 2; });
  std::experimental::erase(d, 1);
  printf("%zu\n", d.size());
}
