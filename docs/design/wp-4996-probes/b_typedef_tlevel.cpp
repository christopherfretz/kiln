#include "common.h"
// boundary: a member typedef of another class, named with class parameters only
template <class T> struct Prov { using sel = typename CondT<noexcept(W<T>()), int, long>::type; };
template <class T> struct has {
  static char test(typename Prov<T>::sel *);
  static double test(...);
  static const bool value = sizeof(test(static_cast<int *>(nullptr))) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
