#include "common.h"
struct Fn { void operator()(int) const noexcept; void operator()(long) const noexcept; };
template <class T> T &&g() noexcept;
template <> long &&g<long>();
template <class F, class T> constexpr bool nt(Tag) { return noexcept(declval<F>()(g<T>())); }
template <class T> struct u : IC<bool, nt<const Fn &, T>(Tag{})> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
