#include "common.h"
template <class T> struct Prov {
  template <class V = T> static typename EI<noexcept(probe(declval<V>())), void>::type f();
};
template <class T> struct has {
  using Sig = void (*)();
  template <class U> static char test(SameDecl<Sig, &U::f> *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
