// [temp.spec.partial.match]/2, [temp.spec.partial.order], [temp.deduct.type]/20,
// [dcl.type.auto.deduct]/4 (WP-4224): partial specializations and function
// templates with placeholder function-pointer, member-pointer, array-pointer,
// and `decltype(auto)` non-type template parameters match and order properly.
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
//@ args: -std=c++23

#include "Inputs/placeholder-fn-ptr.h"

// 1. Core WP-4224 repro: `auto (*P)(int)` partial specialization of `auto P`.
template <class T, auto P> struct W1 { static constexpr int v = 1; };
template <auto (*P)(int)> struct W1<int, P> { static constexpr int v = 2; };
static_assert(W1<int, &fn_i_i>::v == 2);
static_assert(W1<int, &fn_d_i>::v == 2);
static_assert(W1<int, &fn_i_d>::v == 1);
static_assert(W1<double, &fn_i_i>::v == 1);
static_assert(W1<int, 0>::v == 1);
static_assert(W1<int, nullptr>::v == 1);

// 2. Function type adjusted to function pointer ([temp.param]/10).
template <auto P> struct WAdj { static constexpr int v = 1; };
template <auto P(int)> struct WAdj<P> { static constexpr int v = 2; };
static_assert(WAdj<&fn_i_i>::v == 2);
static_assert(WAdj<fn_i_i>::v == 2);
static_assert(WAdj<&fn_i_d>::v == 1);
static_assert(WAdj<0>::v == 1);

// 3. Nested function pointer, trailing return, and variadic function pointer.
template <auto P> struct WNest { static constexpr int v = 1; };
template <auto (*(*P)(int))(double)> struct WNest<P> { static constexpr int v = 2; };
static_assert(WNest<&fn_ret_fp>::v == 2);
static_assert(WNest<&fn_i_i>::v == 1);

template <auto P> struct WVarTrail { static constexpr int v = 1; };
template <auto (*P)(int, ...)> struct WVarTrail<P> { static constexpr int v = 2; };
template <auto (*P)(int) -> auto> struct WVarTrail<P> { static constexpr int v = 3; };
static_assert(WVarTrail<&fn_var>::v == 2);
static_assert(WVarTrail<&fn_i_i>::v == 3);
static_assert(WVarTrail<&fn_i_d>::v == 1);

// 4. Pointer-to-member-function (cv/ref qualifiers) and PMD vs PMF ordering.
template <auto P> struct WPmf { static constexpr int v = 1; };
template <auto (C::*P)(int)> struct WPmf<P> { static constexpr int v = 2; };
template <auto (C::*P)(int) const> struct WPmf<P> { static constexpr int v = 3; };
template <auto (C::*P)(int) &> struct WPmf<P> { static constexpr int v = 4; };
template <auto (C::*P)(int) &&> struct WPmf<P> { static constexpr int v = 5; };
static_assert(WPmf<&C::f>::v == 2);
static_assert(WPmf<&C::fc>::v == 3);
static_assert(WPmf<&C::fr>::v == 4);
static_assert(WPmf<&C::frr>::v == 5);
static_assert(WPmf<&C::g>::v == 1);
static_assert(WPmf<&C::m>::v == 1);

template <auto P> struct WPmdPmf { static constexpr int v = 1; };
template <auto C::*P> struct WPmdPmf<P> { static constexpr int v = 2; };
template <auto (C::*P)(int)> struct WPmdPmf<P> { static constexpr int v = 3; };
static_assert(WPmdPmf<&C::m>::v == 2);
static_assert(WPmdPmf<&C::f>::v == 3);

// Derived-to-base member pointer does not match.
template <auto P> struct WDer { static constexpr int v = 1; };
template <auto (D::*P)(int)> struct WDer<P> { static constexpr int v = 2; };
static_assert(WDer<&D::g>::v == 2);
static_assert(WDer<&B::f>::v == 1);

// 5. Qualification rules: CWG 1584 (`const auto *` never matches fn ptr),
//    exact cv on function return type (`const auto (*)(int)`), and
//    multi-level non-const pointers (`const auto **`, `const auto *C::*`).
template <auto P> struct WConstPtr { static constexpr int v = 1; };
template <const auto *P> struct WConstPtr<P> { static constexpr int v = 2; };
static_assert(WConstPtr<&g_cint>::v == 2);
static_assert(WConstPtr<&fn_i_i>::v == 1);

template <auto P> struct WConstRet { static constexpr int v = 1; };
template <const auto (*P)(int)> struct WConstRet<P> { static constexpr int v = 2; };
static_assert(WConstRet<&fn_cs_i>::v == 2);
static_assert(WConstRet<&fn_s_i>::v == 1);

template <auto P> struct WConstPP { static constexpr int v = 1; };
template <const auto **P> struct WConstPP<P> { static constexpr int v = 2; };
static_assert(WConstPP<&g_cpint>::v == 2);
static_assert(WConstPP<&g_pint>::v == 1);

template <auto P> struct WConstPtrPmd { static constexpr int v = 1; };
template <const auto *C::*P> struct WConstPtrPmd<P> { static constexpr int v = 2; };
static_assert(WConstPtrPmd<&C::cp>::v == 2);
static_assert(WConstPtrPmd<&C::p>::v == 1);

// 6. `noexcept` function pointer partial specialization.
template <auto P> struct WNoexcept { static constexpr int v = 1; };
template <auto (*P)(int) noexcept> struct WNoexcept<P> { static constexpr int v = 2; };
static_assert(WNoexcept<&fn_i_i>::v == 1);
static_assert(WNoexcept<&fn_i_i_ne>::v == 2);

// 7. Function reference partial specialization does not match pointer primary.
template <auto P> struct WRefMismatch { static constexpr int v = 1; };
template <auto (&P)(int)> struct WRefMismatch<P> { static constexpr int v = 2; };
static_assert(WRefMismatch<fn_i_i>::v == 1);

// 8. `decltype(auto)` partial specialization on `auto` and `auto &` primaries.
template <class T, auto P> struct WDeclAuto { static constexpr int v = 1; };
template <decltype(auto) P> struct WDeclAuto<int, P> { static constexpr int v = 2; };
static_assert(WDeclAuto<int, &fn_i_i>::v == 2);
static_assert(WDeclAuto<int, 42>::v == 2);

template <class T, auto &P> struct WDeclAutoRef { static constexpr int v = 1; };
template <decltype(auto) P> struct WDeclAutoRef<int, P> { static constexpr int v = 2; };
static_assert(WDeclAutoRef<int, g_int>::v == 2);

// 9. Pointer-to-array placeholder NTTP.
template <auto P> struct WArr { static constexpr int v = 1; };
template <auto (*P)[3]> struct WArr<P> { static constexpr int v = 2; };
static_assert(WArr<&g_arr3>::v == 2);
static_assert(WArr<&g_carr3>::v == 2);
static_assert(WArr<&g_arr4>::v == 1);

// 10. `requires` clause on placeholder function-pointer partial specialization.
template <class T> concept IsInt = __is_same(T, int);
template <auto P> struct WReq { static constexpr int v = 1; };
template <auto (*P)(int)> requires IsInt<decltype(P(0))>
struct WReq<P> { static constexpr int v = 2; };
static_assert(WReq<&fn_i_i>::v == 2);
static_assert(WReq<&fn_d_i>::v == 1);

// 11. Variable-template partial specialization and ordering.
template <class T, auto P> constexpr int V = 1;
template <auto (*P)(int)> constexpr int V<int, P> = 2;
template <int (*P)(int)> constexpr int V<int, P> = 3;
static_assert(V<double, &fn_i_i> == 1);
static_assert(V<int, &fn_i_d> == 1);
static_assert(V<int, &fn_d_i> == 2);
static_assert(V<int, &fn_i_i> == 3);

// 12. 3-way partial ordering: `auto P` < `auto (*P)(int)` < `int (*P)(int)`.
template <class T, auto P> struct WOrd { static constexpr int v = 1; };
template <auto P> struct WOrd<int, P> { static constexpr int v = 2; };
template <auto (*P)(int)> struct WOrd<int, P> { static constexpr int v = 3; };
template <int (*P)(int)> struct WOrd<int, P> { static constexpr int v = 4; };
static_assert(WOrd<double, &fn_i_i>::v == 1);
static_assert(WOrd<int, &fn_i_d>::v == 2);
static_assert(WOrd<int, &fn_d_i>::v == 3);
static_assert(WOrd<int, &fn_i_i>::v == 4);

// 13. NTTP pack of placeholder function pointers (`auto (*...Ps)(int)`).
template <auto... Ps> struct WPack { static constexpr int v = 1; };
template <auto (*...Ps)(int)> struct WPack<Ps...> { static constexpr int v = 2; };
static_assert(WPack<>::v == 2);
static_assert(WPack<&fn_i_i>::v == 2);
static_assert(WPack<&fn_i_i, &fn_d_i>::v == 2);
static_assert(WPack<&fn_i_i, &fn_i_d>::v == 1);
static_assert(WPack<1>::v == 1);

// 14. Instantiation-dependent placeholder function-pointer NTTP SFINAE.
template <class...> using void_t = void;
struct HasX { using X = int; };
struct NoX {};
template <class T, auto P> struct WDep { static constexpr int v = 1; };
template <class T, auto (*P)(void_t<typename T::X> *)>
struct WDep<T, P> { static constexpr int v = 2; };
static_assert(WDep<HasX, &fn_vp>::v == 2);
static_assert(WDep<NoX, &fn_vp>::v == 1);

// 15. Function template deduction and partial ordering with `auto (*P)(int)`.
template <auto P> struct Hold {};
template <auto (*P)(int)> constexpr int pick_fn(Hold<P>) { return 2; }
template <class T> constexpr int pick_fn(T) { return 1; }
static_assert(pick_fn(Hold<&fn_i_i>{}) == 2);
static_assert(pick_fn(Hold<&fn_i_d>{}) == 1);

template <auto P> constexpr int order_fn(Hold<P>) { return 1; }
template <auto (*P)(int)> constexpr int order_fn(Hold<P>) { return 2; }
static_assert(order_fn(Hold<&fn_i_d>{}) == 1);
static_assert(order_fn(Hold<&fn_d_i>{}) == 2);
static_assert(order_fn(Hold<&fn_i_i>{}) == 2);
