#include "common.h"
struct Fn { void operator()(int) const noexcept; };
template <class F, class T> constexpr bool nt(Tag) { return noexcept(declval<F>().operator()(declval<T>())); }
static_assert(nt<const Fn &, int>(Tag{}));
