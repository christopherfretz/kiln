#include "common.h"
template <class S, S> using SameA = int;
template <class T> struct Prov { static void f() noexcept(noexcept(probe(declval<T>()))); };
template <class T> struct has {
  using Sig = void (*)() noexcept;
  template <class U> static char test(SameA<Sig, &U::f> *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
