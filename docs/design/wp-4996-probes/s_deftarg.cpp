#include "common.h"
template <class T> struct has {
  template <class U, class = typename EI<noexcept(W<U>())>::type> static char test(int);
  template <class U> static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
