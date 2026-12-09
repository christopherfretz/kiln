#include "common.h"
template <class T> struct Prov { static void f() noexcept(noexcept(probe(declval<T>()))); };
template <class T> struct has {
  using Sig = void (*)() noexcept;
  template <class U> static typename SameType<Sig, &U::f>::type *test(int);
  template <class U> static char test(...);
  static const bool value = sizeof(test<Prov<T>>(0)) == sizeof(int *); };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
