#include "common.h"
template <class T> struct Conv { using FP = void (*)(T); operator FP() const noexcept; };
struct Fn : Conv<int> { void operator()(long) const noexcept; };
template <class F, class... A> constexpr bool nt(Tag) { return noexcept(declval<F>()(declval<A>()...)); }
template <class T> struct u : IC<bool, nt<const Fn &, T>(Tag{})> {};
static_assert(!u<int>::value); static_assert(u<long>::value);
