#include "common.h"
template <class T> struct Prov { using enabler = EI<noexcept(W<T>()), int>; };
template <class T> struct has {
  template <class U> static char test(typename U::enabler::type *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
