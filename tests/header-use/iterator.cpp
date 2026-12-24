// A program that uses <iterator> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 3 9 3 3
#include <cstdio>
#include <iterator>
#include <vector>
#include <sstream>
#include <algorithm>
int main() {
  int a[] = {1, 2, 3};
  std::vector<int> v;
  std::copy(std::make_reverse_iterator(a + 3), std::make_reverse_iterator(a),
            std::back_inserter(v));
  std::counted_iterator c(a, 2);
  std::move_iterator m(v.begin());
  std::istringstream s("4 5");
  int t = 0;
  for (std::istream_iterator<int> i(s), e; i != e; ++i)
    t += *i;
  std::common_iterator<std::counted_iterator<int *>, std::default_sentinel_t> k(c);
  int n = 0;
  for (; k != std::default_sentinel; ++k)
    n += *k;
  printf("%d %d %d %d %ld\n", v[0], *m, t, n, (long)std::ssize(v));
}
