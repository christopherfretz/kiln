// A program that uses <experimental/algorithm> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 3
#include <cstdio>
#include <experimental/algorithm>
#include <experimental/functional>
#include <functional>
#include <string>
#include <vector>
#include <random>
int main() {
  namespace x = std::experimental;
  std::string h = "abcabd", n = "abd";
  auto it = x::search(h.begin(), h.end(), x::make_boyer_moore_searcher(n.begin(), n.end()));
  std::vector<int> o;
  std::mt19937 g(1);
  x::sample(h.begin(), h.end(), std::back_inserter(o), 3, g);
  printf("%d %zu\n", (int)(it - h.begin()), o.size());
}
