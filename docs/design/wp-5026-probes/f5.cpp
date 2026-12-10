#include "prelude.h"
template <class T> auto f5(T) { return IC<bool, noexcept(W<T>())>{}; }
template <class T, bool V = decltype(f5(T{}))::value> struct F5 : IC<bool, V> {};
static_assert(F5<int>::value);
static_assert(!F5<long>::value);
