// A program that uses <queue> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 2 4 5
#include <cstdio>
#include <queue>
#include <stack>
#include <vector>
int main() {
  std::priority_queue<int, std::vector<int>, std::greater<>> q;
  for (int i : {3, 1, 2})
    q.push(i);
  std::queue<int> r({1, 2});
  std::stack<int, std::vector<int>> s;
  s.push(4);
  int a[] = {5, 6};
  std::queue t(a, a + 2);
  printf("%d %d %d %d\n", q.top(), r.back(), s.top(), t.front());
}
