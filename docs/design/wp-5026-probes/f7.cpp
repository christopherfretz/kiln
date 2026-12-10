#include "prelude.h"
template <class T> constexpr bool df(T, bool b = noexcept(W<T>())) { return b; }
template <class T, bool V = df(T{})> struct F7 : IC<bool, V> {};
static_assert(F7<int>::value);
static_assert(!F7<long>::value);
