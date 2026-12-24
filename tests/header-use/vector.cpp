// A program that uses <vector> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1 1 7 2 3 2
//@ stdout: 1 3 2 1
#include <cstdio>
#include <vector>
#include <memory>
#include <algorithm>
int main() {
  std::vector<bool> b(9, true);
  b.flip();
  b[3] = true;
  std::vector<std::unique_ptr<int>> u;
  u.push_back(std::make_unique<int>(3));
  u.insert(u.begin(), nullptr);
  std::vector v{1, 2, 3};
  const std::vector w{1, 7};
  v.insert(v.begin() + 1, w.begin(), w.end());
  for (int i : v)
    printf("%d ", i);
  printf("%d\n", (int)std::erase_if(v, [](int i) { return i == 1; }));
  v.assign({4, 5});
  printf("%d %d %zu %d\n", (int)std::count(b.begin(), b.end(), true), *u[1],
         v.capacity() > 1 ? v.size() : 0, (int)(v < std::vector{5}));
}
