#include "common.h"
template <class T> struct Prov { static constexpr bool value = noexcept(probe(declval<T>())); };
template <class T> struct has {
  template <class U> static double test(typename EI<!U::value, int>::type *);
  template <class U> static char test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
