// A program that uses <atomic> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 4 4 1.5 1
#include <cstdio>
#include <atomic>
#include <memory>
int main() {
  std::atomic<int> a{1};
  a += 2;
  struct S {
    int x, y;
  };
  std::atomic<S> s{{1, 2}};
  auto q = s.load();
  std::atomic_ref r(q.x);
  r.fetch_add(3);
  std::atomic<std::shared_ptr<int>> p(std::make_shared<int>(4));
  std::atomic<double> d{1};
  d.fetch_add(.5);
  std::atomic_flag f;
  f.test_and_set();
  a.notify_all();
  printf("%d %d %d %g %d\n", a.load(), q.x, *p.load(), d.load(), f.test());
}
