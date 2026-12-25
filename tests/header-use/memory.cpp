// A program that uses <memory> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 7 1 4 2 8
#include <cstdio>
#include <memory>
int main() {
  auto s = std::make_shared<int[]>(3, 7);
  std::weak_ptr<int[]> w = s;
  std::unique_ptr<int, void (*)(int *)> u(new int(4), [](int *q) { delete q; });
  struct T : std::enable_shared_from_this<T> {};
  auto t = std::make_shared<T>();
  auto t2 = t->shared_from_this();
  std::allocator<int> a;
  int *q = a.allocate(1);
  std::construct_at(q, 5);
  std::destroy_at(q);
  a.deallocate(q, 1);
  auto o = std::make_unique_for_overwrite<int>();
  std::unique_ptr<int> z(new int(8));
  printf("%d %ld %d %ld %d\n", s[2], w.use_count(), *u, t.use_count(), *z);
}
