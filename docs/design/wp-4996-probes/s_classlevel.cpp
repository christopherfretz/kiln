#include "common.h"
template <class T> struct has {
  static char test(typename CondT<noexcept(W<T>()), int *, int>::type);
  static double test(...);
  static const bool value = sizeof(test(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
