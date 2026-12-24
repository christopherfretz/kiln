#include "f.h"
#include <cstdio>
std::function<int()> make_b(int i) { return make(i); }
int use_b(const std::function<int()> &f) { std::function<int()> g = f, h; h = g; return g() + h(); }
int main() {
  int r = 0;
  auto x = make_a(1);
  r += use_b(x);
  auto y = make_b(10);
  r += use_a(y);
  r += use_a(x) + use_b(y);
  std::printf("%d\n", r); // 44
}
