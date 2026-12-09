#include "common.h"
int pick(int); long pick(long);
template <class T> struct Prov { static constexpr auto f = static_cast<decltype(pick(T()))>(0); };
template <class T> struct has {
  using Sig = const int *;
  template <class U> static char test(SameDecl<Sig, &U::f> *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
