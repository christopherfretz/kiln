#include "prelude.h"
template <class T> constexpr bool cf() { return noexcept(W<T>()); }
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <bool> struct En {};
template <> struct En<true> { using type = void; };
template <class T, class = void> struct Prov { static constexpr bool v = false; };
template <class T> struct Prov<T, typename EI<cf<T>(), void>::type> { static constexpr bool v = true; };
template <class T, class = void> struct Prow { static constexpr bool v = false; };
template <class T> struct Prow<T, typename En<cf<T>()>::type> { static constexpr bool v = true; };
static_assert(Prov<int>::v);
static_assert(!Prov<long>::v);
static_assert(Prow<int>::v);
static_assert(!Prow<long>::v);
