// A program that uses <execution> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 1 1
//@ stdout: 15
#include <cstdio>
#include <execution>
#include <algorithm>
#include <vector>
#include <numeric>
int main() {
  std::vector<int> v{3, 1, 2};
  std::sort(std::execution::seq, v.begin(), v.end());
  std::for_each(std::execution::unseq, v.begin(), v.end(), [](int &i) { i *= 2; });
  printf("%d %d %d\n", v[0], (int)std::is_execution_policy_v<std::execution::parallel_policy>,
         (int)std::count(std::execution::seq, v.begin(), v.end(), 4));
  std::vector<int> w(3);
  std::transform(std::execution::seq, v.begin(), v.end(), w.begin(), [](int i) { return i + 1; });
  printf("%d\n", std::reduce(std::execution::unseq, w.begin(), w.end()));
}
