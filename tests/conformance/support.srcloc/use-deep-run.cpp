// [support.srcloc.cons]/2, spec/ast.md §5.8 "Position" (WP-5556): a use
// of a default member initializer through forty others. A consteval call,
// a sizeof and the mask of __builtin_isfpclass have no form but the value
// for that use, at any depth.
//@ expect: run
//@ std: c++20
//@ skip(clang): its time doubles with each level
//@ stdout: 2 1000 1 1000
//@ stdout: 2 1001 1 1001
#include <cstdio>
#include <source_location>
consteval int line(std::source_location s = std::source_location::current()) { return s.line(); }
constexpr int later(std::source_location s = std::source_location::current()) { return s.line(); }
template <int N> struct Nest { Nest<N - 1> in{}; };
template <> struct Nest<0> {
  int half = later() < 500 ? 1 : 2;
  int at = sizeof(later()) == 4 ? line() : 0;
  int zero = __builtin_isfpclass(0.0, sizeof(later()) == 4 ? 0x60 : 0);
  int run = later();
};
template <int N> const Nest<0> &innermost(const Nest<N> &n) { return innermost(n.in); }
template <> const Nest<0> &innermost(const Nest<0> &n) { return n; }
static void row(const Nest<0> &n) { std::printf("%d %d %d %d\n", n.half, n.at, n.zero, n.run); }
#line 1000
int main() { Nest<40> n{}; row(innermost(n));
  row(innermost(*new Nest<40>[2]{Nest<40>{}, {}})); }
