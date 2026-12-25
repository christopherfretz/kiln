#pragma once
// WP-6004: the constant `b` is handed over where a function uses it, `a`, which it
// reads, at the end of the unit. `c`, instantiated there, reads `b` again. The
// number of each chain is the first argument.
inline int starts = 0;
inline int e(int i) { return ++starts, i; }

#define CHAIN(N, A, B)                                                         \
  template <int I> inline A a##N = e(1);                                       \
  template <int I> inline B b##N = a##N<I> + 1;                                \
  template <int I> inline int c##N = b##N<I> + 1;

CHAIN(1, auto, const auto)
CHAIN(2, auto, const int)
CHAIN(3, auto, const auto &)
CHAIN(4, int, const auto)
CHAIN(5, int, const int)
CHAIN(6, int, const auto &)

// `d` reads `c`, and a function template reads `b`.
template <int I> inline auto a7 = e(1);
template <int I> inline const auto b7 = a7<I> + 1;
template <int I> inline int c7 = b7<I> + 1;
template <int I> inline int d7 = c7<I> + 1;
template <int I> int f7() { return b7<I>; }
