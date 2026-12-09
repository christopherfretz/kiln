#include "common.h"
template <class T> struct Lit { constexpr Lit(int) {} constexpr operator bool() const { return noexcept(probe(declval<T>())); } };
template <class T, Lit<T> N> struct has {
  template <class U> static char test(typename EI<N, U>::type *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<int>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T, 0>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
