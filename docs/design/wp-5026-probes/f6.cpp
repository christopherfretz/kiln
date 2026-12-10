#include "prelude.h"
template <class T> struct HX { static constexpr bool value = noexcept(W<T>()); };
template <class T> IC<bool, HX<T>::value> f3(T);
template <class T, bool V = decltype(f3(T{}))::value> struct F6 : IC<bool, V> {};
template <class T, bool V = HX<T>::value> struct F6d : IC<bool, V> {};
static_assert(F6<int>::value);
static_assert(!F6<long>::value);
static_assert(F6d<int>::value);
static_assert(!F6d<long>::value);
