#include "common.h"
template <class T, T v> struct ST { using type = int; };
template <class T> struct Prov { constexpr Prov(int) { if (!noexcept(probe(declval<T>()))) throw 0; } };
template <class T> struct has {
  template <class U> static char test(typename ST<U, 0>::type *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
