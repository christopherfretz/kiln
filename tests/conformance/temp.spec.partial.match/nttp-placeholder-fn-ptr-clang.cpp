// [temp.spec.partial.match]/2, [temp.spec.partial.order], [temp.deduct.type]/20
// (WP-4224): placeholder function-pointer, function-reference, and dependent
// placeholder NTTP cases where clang 19/22 agree (GCC 16.1 diverges or ICEs on
// these shapes).
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++23

#include "Inputs/placeholder-fn-ptr.h"

// 1. `auto (&P)(int)` partial specialization and 3-way ordering on `auto &P`.
template <auto &P> struct WRef { static constexpr int v = 1; };
template <auto (&P)(int)> struct WRef<P> { static constexpr int v = 2; };
static_assert(WRef<fn_i_i>::v == 2);
static_assert(WRef<fn_i_d>::v == 1);

template <class T, auto &P> struct WRefOrd { static constexpr int v = 1; };
template <auto &P> struct WRefOrd<int, P> { static constexpr int v = 2; };
template <auto (&P)(int)> struct WRefOrd<int, P> { static constexpr int v = 3; };
template <int (&P)(int)> struct WRefOrd<int, P> { static constexpr int v = 4; };
static_assert(WRefOrd<double, fn_i_i>::v == 1);
static_assert(WRefOrd<int, fn_i_d>::v == 2);
static_assert(WRefOrd<int, fn_d_i>::v == 3);
static_assert(WRefOrd<int, fn_i_i>::v == 4);

// 2. `const auto (*P)(int)` is more specialized than `auto (*P)(int)` (return
//    type cv does not qualify-convert).
template <auto P> struct WConstRetOrd { static constexpr int v = 1; };
template <auto (*P)(int)> struct WConstRetOrd<P> { static constexpr int v = 2; };
template <const auto (*P)(int)> struct WConstRetOrd<P> { static constexpr int v = 3; };
static_assert(WConstRetOrd<&fn_s_i>::v == 2);
static_assert(WConstRetOrd<&fn_cs_i>::v == 3);

// 3. Reference-returning function pointers (`auto&` vs `const auto&`).
template <auto P> struct WRefRet { static constexpr int v = 1; };
template <auto &(*P)(int)> struct WRefRet<P> { static constexpr int v = 2; };
template <const auto &(*P)(int)> struct WRefRet<P> { static constexpr int v = 3; };
static_assert(WRefRet<&fn_i_i>::v == 1);
static_assert(WRefRet<&fn_ri_i>::v == 2);
static_assert(WRefRet<&fn_cri_i>::v == 3);

// 4. Qualification conversion on single-level `const auto *` and `const auto C::*`
//    (while CWG 1584 rejects function / member-function pointers).
template <auto P> struct WQualPtr { static constexpr int v = 1; };
template <const auto *P> struct WQualPtr<P> { static constexpr int v = 2; };
static_assert(WQualPtr<&g_cint>::v == 2);
static_assert(WQualPtr<&g_int>::v == 2);
static_assert(WQualPtr<&fn_i_i>::v == 1);

template <auto P> struct WQualPmd { static constexpr int v = 1; };
template <const auto C::*P> struct WQualPmd<P> { static constexpr int v = 2; };
static_assert(WQualPmd<&C::cm>::v == 2);
static_assert(WQualPmd<&C::m>::v == 2);
static_assert(WQualPmd<&C::f>::v == 1);

// 5. Deducing a type parameter from inside a placeholder NTTP type.
template <auto P> struct WDepParam { static constexpr int v = 1; };
template <class T, auto (*P)(T)> struct WDepParam<P> {
  static constexpr int v = 2;
  using param = T;
};
static_assert(WDepParam<&fn_i_i>::v == 2);
static_assert(__is_same(WDepParam<&fn_i_i>::param, int));
static_assert(__is_same(WDepParam<&fn_i_d>::param, double));
static_assert(__is_same(WDepParam<&fn_cs_i>::param, int));

template <auto P> struct WDepPmf { static constexpr int v = 1; };
template <class C1, class A, auto (C1::*P)(A)> struct WDepPmf<P> {
  static constexpr int v = 2;
  using cls = C1;
  using arg = A;
};
static_assert(WDepPmf<&C::f>::v == 2);
static_assert(__is_same(WDepPmf<&C::f>::cls, C));
static_assert(__is_same(WDepPmf<&C::f>::arg, int));
static_assert(__is_same(WDepPmf<&C::g>::arg, double));

template <auto P> struct WDepPtrRet { static constexpr int v = 1; };
template <class T, auto *(*P)(T)> struct WDepPtrRet<P> {
  static constexpr int v = 2;
  using param = T;
};
static_assert(WDepPtrRet<&fn_pi_i>::v == 2);
static_assert(__is_same(WDepPtrRet<&fn_pi_i>::param, int));
static_assert(WDepPtrRet<&fn_i_i>::v == 1);

template <auto P> struct WDepConstRet { static constexpr int v = 1; };
template <class T, const auto (*P)(T)> struct WDepConstRet<P> {
  static constexpr int v = 2;
  using param = T;
};
static_assert(WDepConstRet<&fn_cs_i>::v == 2);
static_assert(__is_same(WDepConstRet<&fn_cs_i>::param, int));
static_assert(WDepConstRet<&fn_s_i>::v == 1);
