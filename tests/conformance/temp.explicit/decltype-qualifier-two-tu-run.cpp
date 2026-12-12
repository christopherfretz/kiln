// [temp.explicit]/3, [expr.prim.id.qual]/1 (WP-4917): two-TU link and runtime
// test pairing `extern template` declarations through `decltype(...)` in TU1
// with explicit instantiation definitions through `decltype(...)` in TU2.
//@ expect: run
//@ std: c++20
//@ unit: Inputs/decltype-qualifier-tu2.cpp
//@ stdout: 42 9 3 5 11

#include "Inputs/decltype_qualifier_tu2.h"

extern "C" int printf(const char *, ...);

extern template struct decltype(a)::B<int>;
extern template union decltype(a)::U<int>;
extern template struct decltype(o)::Inner;
extern template struct decltype(o)::Sub<double>;
extern template struct decltype(o)::Inner::Deep<int>;

int main() {
  struct decltype(a)::B<int> b;
  union decltype(a)::U<int> u{1};
  struct decltype(o)::Inner inner;
  struct decltype(o)::Sub<double> sub;
  struct decltype(o)::Inner::Deep<int> deep;
  printf("%d %d %d %d %d\n", b.f(), u.h(), inner.k(), sub.m(), deep.d());
  return 0;
}
