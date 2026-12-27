// A program that uses <functional> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 3 7 5 1
//@ stdout: 5
#include <cstdio>
#include <functional>
#include <memory>
int main() {
  std::function<int(int)> f = [](int i) { return i + 1; };
  std::move_only_function<int() const> m = [q = std::make_unique<int>(3)] { return *q; };
  auto b = std::bind_front(std::minus<>(), 10);
  struct S {
    int v;
    int g(int i) const { return v + i; }
  } s{1};
  std::boyer_moore_horspool_searcher h("b", "b" + 1);
  printf("%d %d %d %d %d\n", f(1), m(), b(3), std::invoke(&S::g, s, 4),
         std::invoke_r<int>(std::mem_fn(&S::v), s));
  int r = 1;
  std::reference_wrapper w(r);
  w.get() = 5;
  printf("%d\n", r);
}
