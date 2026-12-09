#include "common.h"
struct BA { static void f() noexcept; }; struct BB { static void f(); };
template <class T> struct Prov : CondT<noexcept(W<T>()), BA, BB>::type {};
template <class T> struct has {
  using Sig = void (*)() noexcept;
  template <class U> static char test(SameDecl<Sig, &U::f> *);
  template <class U> static double test(...);
  static const bool value = sizeof(test<Prov<T>>(nullptr)) == 1; };
template <class T> struct u : IC<bool, has<T>::value> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
