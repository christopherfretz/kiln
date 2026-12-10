#include "prelude.h"
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T, class = void> struct Prov { static constexpr bool v = false; };
template <class T> struct Prov<T, typename EI<noexcept(W<T>()), void>::type> { static constexpr bool v = true; };
static_assert(Prov<int>::v);
static_assert(!Prov<long>::v);
