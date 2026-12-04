// [temp.spec.partial.match]/2, [dcl.type.auto.deduct]/4 (WP-4224): constrained
// placeholder NTTPs (`C auto (*P)(int)`, `C auto *P`, `C auto (C::*P)(int)`,
// `C<T> auto (*P)(int)`, `C decltype(auto) P`) check their type-constraint
// against the deduced placeholder type during partial specialization matching.
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
//@ skip(clang): clang 19/22 reject constrained placeholders other than bare auto on non-type template parameters
//@ args: -std=c++23

#include "Inputs/placeholder-fn-ptr.h"

template <class T> concept IsInt = __is_same(T, int);
template <class T, class U> concept Same = __is_same(T, U);

template <auto P> struct WFn { static constexpr int v = 1; };
template <IsInt auto (*P)(int)> struct WFn<P> { static constexpr int v = 2; };
static_assert(WFn<&fn_i_i>::v == 2);
static_assert(WFn<&fn_d_i>::v == 1);
static_assert(WFn<&fn_i_d>::v == 1);

template <auto P> struct WPtr { static constexpr int v = 1; };
template <IsInt auto *P> struct WPtr<P> { static constexpr int v = 2; };
inline double g_dbl = 0.0;
static_assert(WPtr<&g_int>::v == 2);
static_assert(WPtr<&g_dbl>::v == 1);

template <auto P> struct WPmf { static constexpr int v = 1; };
template <IsInt auto (C::*P)(int)> struct WPmf<P> { static constexpr int v = 2; };
struct C2 { int fi(int); double fd(int); };
template <auto P> struct WPmf2 { static constexpr int v = 1; };
template <IsInt auto (C2::*P)(int)> struct WPmf2<P> { static constexpr int v = 2; };
static_assert(WPmf<&C::f>::v == 2);
static_assert(WPmf2<&C2::fi>::v == 2);
static_assert(WPmf2<&C2::fd>::v == 1);

template <class T, auto P> struct WDepCon { static constexpr int v = 1; };
template <class T, Same<T> auto (*P)(int)> struct WDepCon<T, P> { static constexpr int v = 2; };
static_assert(WDepCon<int, &fn_i_i>::v == 2);
static_assert(WDepCon<int, &fn_d_i>::v == 1);
static_assert(WDepCon<double, &fn_d_i>::v == 2);

template <class T, auto P> struct WDeclAutoCon { static constexpr int v = 1; };
template <IsInt decltype(auto) P> struct WDeclAutoCon<int, P> { static constexpr int v = 2; };
static_assert(WDeclAutoCon<int, 42>::v == 2);
static_assert(WDeclAutoCon<int, 3.14>::v == 1);
