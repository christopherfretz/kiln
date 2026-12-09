#include "common.h"
struct Fn { void operator()(int) const noexcept; void operator()(long) const noexcept; };
// single template, verified result type, fixed spec: signature may only decide well-formedness
template <class T> auto g() noexcept -> decltype(declval<typename EI<true, T>::type>());
template <class F, class T> constexpr bool nt(Tag) { return noexcept(declval<F>()(g<T>())); }
template <class T> struct u : IC<bool, nt<const Fn &, T>(Tag{})> {};
static_assert(u<int>::value); static_assert(u<long>::value);
