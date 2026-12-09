#include "common.h"
struct Fn { void operator()(int) const noexcept; void operator()(long) const noexcept; };
namespace a { template <class T> auto g() noexcept -> typename EI<noexcept(W<T>()), T &&>::type; }
namespace b { template <class T> auto g() -> typename EI<!noexcept(W<T>()), T &&>::type; }
using a::g; using b::g;
template <class F, class T> constexpr bool nt(Tag) { return noexcept(declval<F>()(g<T>())); }
template <class T> struct u : IC<bool, nt<const Fn &, T>(Tag{})> {};
static_assert(u<int>::value); static_assert(!u<long>::value);
