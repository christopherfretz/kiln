// [stmt.if]/2, [expr.const] (WP-5852): an immediate invocation in a default
// member initializer used in a discarded statement is evaluated, and what
// the evaluation names (here a static data member that `substitute` takes as
// a template argument) belongs to the discarded initializer from clang 22's
// level on: nothing starts it.
//@ expect: run
//@ std: c++26
//@ args: -freflection -I tests/support
//@ skip(clang): clang 22 does not implement P2996 reflection
#include "kiln_meta.h"
extern "C" int printf(const char *, ...);
int started = 0;
int start(int n) {
  started |= 1 << n;
  return n;
}
template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);
template <int &R> struct TR {};
template <int N> consteval int one_more() {
  return 1 + (std::meta::substitute(^^TR, {^^X<N>::m}) != ^^int);
}
template <int N> struct G {
  char b{(1 << one_more<N>()) / one_more<N>()};
};
inline int discarded() {
  if constexpr (false) {
    G<1>{};
  }
  return 0;
}
int main() {
  int want = __clang_major__ < 22 ? 1 << 1 : 0;
  if (started != want) printf("started %x, want %x\n", started, want);
  return started != want || discarded();
}
