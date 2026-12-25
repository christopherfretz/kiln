#pragma once
// WP-6004: a constant static data member `B::v` whose type comes from its
// initializer is handed over where a function uses it, as a variable template
// specialization is. `C::v` reads it, and it reads `A::v`.
inline int starts = 0;
inline int e(int i) { return ++starts, i; }

#define CHAIN(N, TA, TB)                                                       \
  namespace n##N {                                                             \
  template <int I> struct A { static inline TA v = e(1); };                    \
  template <int I> struct B { static inline TB v = A<I>::v + 1; };             \
  template <int I> struct C { static inline auto v = B<I>::v + 1; };           \
  inline int p() { return B<1>::v; }                                           \
  inline int q() { return C<1>::v; }                                           \
  inline int u2() { return A<2>::v; }                                          \
  inline int p2() { return B<2>::v; }                                          \
  inline int q2() { return C<2>::v; }                                          \
  }

CHAIN(1, auto, const auto)
CHAIN(2, auto, const auto &)
CHAIN(3, int, const auto)
CHAIN(4, int, const auto &)

// Between variable templates: only the reader is used.
template <class T> inline int base = e(1);
template <class T> struct S {
  static inline const auto x = base<T> + 1;
  static inline const auto &r = base<T> + 1;
  static inline auto &&f = base<T> + 1;
};
template <class T> inline auto read_x = S<T>::x + 1;
template <class T> inline auto read_r = S<T>::r + 1;
template <class T> inline auto read_f = S<T>::f + 1;
inline int x() { return read_x<char>; }
inline int r() { return read_r<short>; }
inline int f() { return read_f<long>; }
