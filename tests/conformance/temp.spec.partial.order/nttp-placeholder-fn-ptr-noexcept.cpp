// [temp.spec.partial.order], [temp.deduct.type]/20 (WP-4224): `auto (*P)(int)
// noexcept` is more specialized than `auto (*P)(int)` (clang 22 and GCC 16.1
// select the `noexcept` specialization for a `noexcept` function pointer;
// clang 19 reports an ambiguity).
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
//@ requires: clang>=22
//@ args: -std=c++23

inline int fn_i_i(int) { return 0; }
inline int fn_i_i_ne(int) noexcept { return 0; }
inline int fn_i_d(double) { return 0; }

template <auto P> struct W { static constexpr int v = 1; };
template <auto (*P)(int)> struct W<P> { static constexpr int v = 2; };
template <auto (*P)(int) noexcept> struct W<P> { static constexpr int v = 3; };
static_assert(W<&fn_i_i>::v == 2);
static_assert(W<&fn_i_i_ne>::v == 3);
static_assert(W<&fn_i_d>::v == 1);
