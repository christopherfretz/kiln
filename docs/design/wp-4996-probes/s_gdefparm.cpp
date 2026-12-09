#include "common.h"
struct Fn { void operator()(int) const noexcept; void operator()(long) const noexcept; };
struct D { D() noexcept; D(int); };
template <class T> T &&g(D = typename CondT<noexcept(W<T>()), D, int>::type()) noexcept;
template <class F, class T> constexpr bool nt(Tag) { return noexcept(declval<F>()(g<T>())); }
template <class T> struct u : IC<bool, nt<const Fn &, T>(Tag{})> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
