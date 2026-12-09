#include "common.h"
template <class T> struct has {
  using P = typename CondT<noexcept(W<T>()), int *, int>::type;
  template <class U> static char test(P, U * = nullptr);
  template <class U> static char test2(P);
  template <class U> static double test2(...);
  static const bool value = sizeof(test2<T>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
